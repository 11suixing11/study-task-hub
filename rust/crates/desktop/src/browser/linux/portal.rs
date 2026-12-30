use super::*;
use study_task_app::portal as service;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Job {
    Login,
    Catalog,
    Sync,
    Clear,
}

pub(crate) fn run(
    path: &Path,
    id: &str,
    job: Job,
    sel: &Selection,
    stop: &AtomicBool,
) -> Outcome<service::Report> {
    check(stop)?;
    service::home(id).ok_or("未知平台")?;
    let client = Client::new(path, id, Purpose::Metadata, stop)?;
    if job == Job::Clear {
        client.call(Request::Clear, stop)?;
        return Ok(service::Report::default());
    }
    if job == Job::Login {
        client.call(Request::Login, stop)?;
    }
    let mut gate = Ok(());
    let report = service::run(
        id,
        (job == Job::Sync).then_some(sel),
        &Local,
        |url, mode| {
            check(stop)?;
            gate?;
            if !service::allowed(id, url)
                || !service::browse(id, url)
                || !matches!(mode, "courses" | "tasks")
            {
                return Err(BLOCKED);
            }
            let result = client.call(
                Request::List {
                    url: url.into(),
                    mode: mode.into(),
                },
                stop,
            );
            if let Err(issue @ (LOGIN | BLOCKED | LIMIT | CANCEL | INIT)) = result {
                gate = Err(issue);
            }
            result
        },
    );
    check(stop)?;
    gate?;
    report
}
