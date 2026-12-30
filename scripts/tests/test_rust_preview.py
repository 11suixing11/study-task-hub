"""离线回归测试。所有进程和窗口调用均为模拟，数据库使用项目的建表语句。"""

import ctypes
import importlib.util
import json
import sqlite3
import subprocess
import tempfile
import unittest
from contextlib import closing, redirect_stdout
from io import StringIO
from pathlib import Path
from unittest.mock import Mock, patch


SCRIPTS = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("preview", SCRIPTS / "test-rust-preview.py")
preview = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(preview)
SCHEMA = (SCRIPTS.parent / "rust/crates/task-store/src/schema.sql").read_text(encoding="utf-8")


def create_database(path):
    path.parent.mkdir(exist_ok=True)
    with closing(sqlite3.connect(path)) as db:
        db.executescript(SCHEMA + "\nPRAGMA application_id=0x53544852; PRAGMA user_version=1;")


class PreviewTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.package = Path(temp.name).resolve() / "测试 包"
        self.package.mkdir()
        for name in ("StudyTaskHub-Rust.exe", "WebView2Loader.dll", "演示模式.cmd"):
            (self.package / name).touch()
        self.win = Mock(system_root="system")
        self.win.is_local.return_value = True
        self.win.find.return_value = 111
        self.win.matches.return_value = True
        self.win.post.return_value = True
        self.child = Mock(pid=222)
        self.child.poll.side_effect = lambda: self.child.returncode
        self.child.returncode = None
        self.child.wait.side_effect = self.exit_cleanly
        popen = patch.object(preview.subprocess, "Popen", return_value=self.child)
        self.spawn = popen.start()
        self.addCleanup(popen.stop)
        sleep = patch.object(preview.time, "sleep")
        sleep.start()
        self.addCleanup(sleep.stop)

    def exit_cleanly(self, timeout):
        self.child.returncode = 0
        return 0

    def run_package(self):
        report = {}
        preview.accept(self.package, self.win, report)
        return report

    def test_demo_then_two_normal_runs_share_only_fresh_storage(self):
        roots = []

        def start(args, *, executable, cwd, env, shell, **kwargs):
            self.assertEqual(executable, str(self.package / "StudyTaskHub-Rust.exe"))
            self.assertEqual(args, [executable] if roots else [executable, "--demo"])
            self.assertEqual(Path(cwd), self.package)
            self.assertFalse(shell)
            root = Path(env["LOCALAPPDATA"])
            self.assertEqual(root.parent, self.package)
            self.assertEqual(set(env), {
                "SystemRoot", "WINDIR", "APPDATA", "LOCALAPPDATA", "USERPROFILE",
                "TMP", "TEMP", "ProgramData", "ALLUSERSPROFILE",
            })
            self.assertEqual(env["ProgramData"], str(root))
            self.assertEqual(env["ALLUSERSPROFILE"], str(root))
            if roots:
                self.assertEqual(root, roots[0])
            db_path = root / "StudyTaskHub-Rust-Preview" / "preview.db"
            if len(roots) == 1:
                create_database(db_path)
            elif len(roots) == 2:
                with closing(sqlite3.connect(db_path)) as db:
                    self.assertEqual(db.execute("SELECT count(*) FROM settings").fetchone(), (1,))
            else:
                self.assertEqual(list(root.iterdir()), [])
            roots.append(root)
            self.child.returncode = None
            return self.child

        self.spawn.side_effect = start
        report = self.run_package()
        self.assertEqual(len(roots), 3)
        self.assertFalse(roots[0].exists())
        self.assertTrue(report["persistent"])
        self.assertEqual(self.win.post.call_count, 3)
        self.win.post.assert_called_with(111, 0x0010, 0, 0)
        self.child.kill.assert_not_called()

    def test_missing_loader_or_nonlocal_package_never_starts(self):
        self.win.is_local.return_value = False
        with self.assertRaises(preview.Failure):
            self.run_package()
        self.win.is_local.return_value = True
        (self.package / "WebView2Loader.dll").unlink()
        with self.assertRaises(preview.Failure):
            self.run_package()
        self.spawn.assert_not_called()

    def test_demo_database_and_profile_are_rejected(self):
        for name in ("preview.db", "webview-profile-pta", "study-profiles"):
            def start(*args, env, **kwargs):
                app = Path(env["LOCALAPPDATA"]) / "StudyTaskHub-Rust-Preview"
                app.mkdir()
                if name == "preview.db":
                    (app / name).touch()
                else:
                    (app / name).mkdir()
                self.child.returncode = None
                return self.child

            self.spawn.side_effect = start
            with self.subTest(name=name), self.assertRaises(preview.Failure):
                self.run_package()
            self.assertEqual(self.spawn.call_count, 1)
            self.spawn.reset_mock()
        self.assertEqual(self.win.post.call_count, 3)
        self.child.kill.assert_not_called()

    def test_only_read_child_title_and_require_exact_match(self):
        win = object.__new__(preview.Windows)

        def owner(hwnd, output):
            ctypes.cast(output, ctypes.POINTER(preview.w.DWORD))[0] = 222
            return 1

        def title(hwnd, buffer, size):
            buffer.value = preview.TITLE if hwnd == 111 else preview.TITLE + "!"
            return len(buffer.value)

        win.owner = owner
        win.visible = Mock(return_value=True)
        win.title = Mock(side_effect=title)
        self.assertFalse(win.matches(111, 333))
        win.title.assert_not_called()
        self.assertFalse(win.matches(112, 222))
        self.assertTrue(win.matches(111, 222))

    def test_early_exit_does_not_touch_other_windows(self):
        self.child.returncode = 0
        with self.assertRaises(preview.Failure):
            self.run_package()
        self.win.find.assert_not_called()
        self.win.post.assert_not_called()
        self.child.kill.assert_not_called()

    def test_startup_timeout_does_not_send_close(self):
        self.win.find.return_value = None
        with patch.object(preview.time, "monotonic", side_effect=[0, 1, 31]):
            with self.assertRaises(preview.Failure):
                self.run_package()
        self.win.post.assert_not_called()
        self.child.kill.assert_called_once_with()

    def test_window_changed_before_close(self):
        self.win.matches.return_value = False
        with self.assertRaises(preview.Failure):
            self.run_package()
        self.win.matches.assert_called_with(111, 222)
        self.win.post.assert_not_called()
        self.child.kill.assert_called_once_with()

    def test_stalled_close_reaps_only_child_and_cleans_up(self):
        self.child.wait.side_effect = [subprocess.TimeoutExpired("test", 1), 1]
        with self.assertRaises(preview.Failure):
            self.run_package()
        self.child.kill.assert_called_once_with()
        self.assertEqual(self.child.wait.call_count, 2)
        self.assertFalse(Path(self.spawn.call_args.kwargs["env"]["LOCALAPPDATA"]).exists())
        self.assertTrue((self.package / "演示模式.cmd").is_file())

    def test_bad_database_is_rejected_before_writing(self):
        for index, sql in enumerate((
            "PRAGMA application_id=0",
            "PRAGMA user_version=2",
            "INSERT INTO tasks(id,revision,payload) VALUES('test',1,'{}')",
            "INSERT INTO platform_sessions(platform_id) VALUES('test')",
            "PRAGMA foreign_keys=OFF; INSERT INTO reminders(id,task_id,kind,due_utc) "
            "VALUES('test','missing',1,1)",
            "CREATE TABLE bad(n CHECK(n>0)); PRAGMA ignore_check_constraints=ON; "
            "INSERT INTO bad VALUES(0)",
        )):
            with self.subTest(case=index):
                path = self.package / f"{index}.db"
                create_database(path)
                with closing(sqlite3.connect(path)) as db:
                    db.executescript(sql)
                    with self.assertRaises(preview.Failure):
                        preview.check_database(path, "marker", first=True)
                    self.assertEqual(db.execute("SELECT count(*) FROM settings").fetchone(), (0,))

    def test_reopen_cannot_create_database_or_replace_lost_marker(self):
        path = self.package / "preview.db"
        with self.assertRaises((preview.Failure, sqlite3.Error)):
            preview.check_database(path, "marker", first=False)
        self.assertFalse(path.exists())
        create_database(path)
        preview.check_database(path, "marker", first=True)
        with self.assertRaises(preview.Failure):
            preview.check_database(path, "other", first=False)
        preview.check_database(path, "marker", first=False)

    def test_invalid_arguments_return_only_redacted_json(self):
        with redirect_stdout(StringIO()) as output:
            self.assertNotEqual(preview.main(["--unknown", "test-private"]), 0)
        self.assertFalse(json.loads(output.getvalue())["ok"])
        self.assertNotIn("test-private", output.getvalue())


if __name__ == "__main__":
    unittest.main()
