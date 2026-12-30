use super::*;
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteArray, JClass, JObject, JString, JValue},
    sys::{jboolean, jint, jlong},
};
use std::{path::PathBuf, sync::OnceLock};

static VM: OnceLock<JavaVM> = OnceLock::new();
static ACTIVITY: Mutex<Option<GlobalRef>> = Mutex::new(None);
static DB: OnceLock<PathBuf> = OnceLock::new();
static DESTROYED: AtomicBool = AtomicBool::new(false);

/// # Safety
/// Called once in android_main with the AndroidApp's live Activity global reference.
pub unsafe fn attach(activity: *mut std::ffi::c_void, root: &Path) -> Outcome<()> {
    // android-activity 0.6.2 has already initialized ndk-context with the
    // Application. Only the Activity can host windows, so retain it separately.
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(|_| INIT)?;
    let mut env = vm.get_env().map_err(|_| INIT)?;
    if activity.is_null() {
        return Err(INIT);
    }
    let local = unsafe { JObject::from_raw(activity.cast()) };
    let global = env.new_global_ref(&local).map_err(|_| INIT)?;
    let actual: String = env
        .with_local_frame(8, |env| -> jni::errors::Result<String> {
            let files = env
                .call_method(&global, "getFilesDir", "()Ljava/io/File;", &[])?
                .l()?;
            let path = JString::from(
                env.call_method(files, "getAbsolutePath", "()Ljava/lang/String;", &[])?
                    .l()?,
            );
            Ok(env.get_string(&path)?.into())
        })
        .map_err(|_| INIT)?;
    if !root.is_absolute() || root != Path::new(&actual) || root.is_symlink() {
        return Err(INIT);
    }
    DB.set(root.join("tasks.db")).map_err(|_| INIT)?;
    VM.set(vm).map_err(|_| INIT)?;
    *ACTIVITY.lock().map_err(|_| INIT)? = Some(global);
    Ok(())
}

pub fn database() -> Option<&'static Path> {
    DB.get().map(|p| p.as_path())
}

pub fn destroyed() -> bool {
    DESTROYED.load(Ordering::Acquire)
}

pub fn detach() {
    FOREGROUND.store(false, Ordering::Release);
    stop_session(0);
    if let Ok(mut a) = ACTIVITY.lock() {
        *a = None;
    }
}

fn call<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Outcome<T> {
    let activity = ACTIVITY.lock().map_err(|_| INIT)?.clone().ok_or(INIT)?;
    let mut env = VM
        .get()
        .ok_or(INIT)?
        .attach_current_thread()
        .map_err(|_| INIT)?;
    // eframe's thread is already attached and will not return to Java in
    // between frames. Reclaim all JNI locals even on errors.
    let result = env.with_local_frame(16, |env| f(env, activity.as_obj()));
    result.map_err(|_| {
        let _ = env.exception_clear();
        INIT
    })
}

pub fn protect(purpose: i32, seal: bool, bytes: &[u8]) -> Outcome<Vec<u8>> {
    call(|env, activity| {
        let bytes = env.byte_array_from_slice(bytes)?;
        let output = env
            .call_method(
                activity,
                "protect",
                "(IZ[B)[B",
                &[
                    JValue::Int(purpose),
                    JValue::Bool(seal.into()),
                    JValue::Object(&bytes),
                ],
            )?
            .l()?;
        env.convert_byte_array(JByteArray::from(output))
    })
}

pub fn notify(title: &str, message: &str) -> bool {
    call(|env, activity| {
        let title = env.new_string(title)?;
        let message = env.new_string(message)?;
        env.call_method(
            activity,
            "notifyDue",
            "(Ljava/lang/String;Ljava/lang/String;)Z",
            &[JValue::Object(&title), JValue::Object(&message)],
        )?
        .z()
    })
    .unwrap_or(false)
}

pub(super) fn post(
    view: &View,
    ticket: i64,
    action: Action,
    source: &str,
    generation: i64,
    body: &str,
) -> Outcome<()> {
    call(|env, activity| {
        let platform = env.new_string(&view.platform)?;
        let source = env.new_string(source)?;
        let body = env.new_string(body)?;
        env.call_method(
            activity,
            "request",
            "(JJIJLjava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Long(view.id),
                JValue::Long(ticket),
                JValue::Int(action as i32),
                JValue::Long(generation),
                JValue::Object(&platform),
                JValue::Object(&source),
                JValue::Object(&body),
            ],
        )?;
        Ok(())
    })
}

pub(super) fn close(sid: i64) {
    let _ = call(|env, activity| {
        env.call_method(activity, "closeBrowser", "(J)V", &[JValue::Long(sid)])?;
        Ok(())
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_studytaskhub_rust_HubActivity_lifecycle(
    _: JNIEnv,
    _: JClass,
    state: jint,
) {
    if state < 0 {
        DESTROYED.store(true, Ordering::Release);
    }
    FOREGROUND.store(state == 1 && !destroyed(), Ordering::Release);
    if state != 1 {
        stop_session(0);
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_studytaskhub_rust_HubActivity_closed(
    _: JNIEnv,
    _: JClass,
    sid: jlong,
) {
    stop_session(sid);
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_studytaskhub_rust_HubActivity_current(
    _: JNIEnv,
    _: JClass,
    sid: jlong,
    ticket: jlong,
) -> jboolean {
    ACTIVE
        .lock()
        .is_ok_and(|s| s.as_ref().is_some_and(|s| s.accepts(sid, ticket)))
        .into()
}

fn text(env: &mut JNIEnv, s: JString, limit: usize) -> Outcome<String> {
    let raw = env.get_string(&s).map_err(|_| INIT)?;
    if raw.to_bytes().len() > limit {
        return Err(failure(-5));
    }
    Ok(raw.into())
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_studytaskhub_rust_HubActivity_permitted(
    mut env: JNIEnv,
    _: JClass,
    sid: jlong,
    source: JString,
) -> jboolean {
    let Ok(source) = text(&mut env, source, 16384) else {
        return 0;
    };
    ACTIVE
        .lock()
        .is_ok_and(|s| s.as_ref().is_some_and(|s| s.id == sid && s.allows(&source)))
        .into()
}

#[unsafe(no_mangle)]
extern "system" fn Java_io_github_studytaskhub_rust_HubActivity_deliver(
    mut env: JNIEnv,
    _: JClass,
    sid: jlong,
    ticket: jlong,
    code: jint,
    generation: jlong,
    source: JString,
    result: JString,
) {
    let Ok(mut slot) = ACTIVE.lock() else { return };
    let Some(session) = slot.as_mut() else { return };
    let Some(pending) = session.take(sid, ticket) else {
        return;
    };
    let reply = (|| {
        if code != 0 {
            return Err(failure(code));
        }
        let source = text(&mut env, source, 16384)?;
        if session.mode != Action::Clear && (generation <= 0 || !session.allows(&source)) {
            return Err(CHANGED);
        }
        let limit = if session.mode == Action::Study {
            MAX_STUDY
        } else {
            MAX_JSON
        };
        let body = text(&mut env, result, limit)?;
        Ok(Reply {
            document: Document { source, generation },
            body,
        })
    })();
    let _ = pending.tx.try_send(reply);
}
