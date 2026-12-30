CREATE TABLE tasks (
    id TEXT PRIMARY KEY NOT NULL,
    revision INTEGER NOT NULL,
    source_key TEXT UNIQUE,
    payload TEXT NOT NULL,
    protected_link BLOB
);
CREATE TABLE settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
CREATE TABLE platform_sessions (
    platform_id TEXT PRIMARY KEY NOT NULL,
    protected_cookies BLOB,
    saved_utc INTEGER,
    checked_utc INTEGER,
    state TEXT NOT NULL DEFAULT 'saved'
);
CREATE TABLE reminders (
    id TEXT PRIMARY KEY NOT NULL,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    due_utc INTEGER NOT NULL,
    deadline_utc INTEGER,
    state TEXT NOT NULL DEFAULT 'scheduled', requested_utc INTEGER,
    lease_until_utc INTEGER,
    next_attempt_utc INTEGER,
    attempts INTEGER NOT NULL DEFAULT 0,
    error_code TEXT
);
CREATE INDEX reminders_due ON reminders(state, due_utc);
CREATE TABLE sync_runs (
    id TEXT PRIMARY KEY NOT NULL,
    platform_id TEXT NOT NULL,
    started_utc INTEGER NOT NULL,
    finished_utc INTEGER,
    result TEXT NOT NULL,
    coverage TEXT NOT NULL,
    error_code TEXT
);
CREATE TABLE sync_course_results (
    sync_run_id TEXT NOT NULL REFERENCES sync_runs(id) ON DELETE CASCADE,
    course_key TEXT NOT NULL,
    result TEXT NOT NULL,
    observed_count INTEGER NOT NULL DEFAULT 0,
    saved_count INTEGER NOT NULL DEFAULT 0,
    error_code TEXT,
    PRIMARY KEY(sync_run_id, course_key)
);
