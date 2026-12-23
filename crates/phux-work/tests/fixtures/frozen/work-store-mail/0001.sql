PRAGMA user_version = 3;
CREATE TABLE objective (
    id BLOB NOT NULL PRIMARY KEY CHECK (length(id) = 16),
    repo TEXT NOT NULL,
    alias_number INTEGER NOT NULL CHECK (alias_number > 0),
    display_alias TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    state TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision >= 1),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    archived INTEGER NOT NULL CHECK (archived IN (0, 1)),
    UNIQUE (repo, alias_number)
);
CREATE TABLE alias_counter (
    repo TEXT NOT NULL PRIMARY KEY,
    next_number INTEGER NOT NULL CHECK (next_number >= 1)
);
CREATE TABLE run (
    id BLOB NOT NULL PRIMARY KEY CHECK (length(id) = 16),
    objective_id BLOB NOT NULL REFERENCES objective(id),
    ordinal INTEGER NOT NULL CHECK (ordinal > 0),
    agent_kind TEXT NOT NULL,
    state TEXT NOT NULL,
    started_at TEXT,
    ended_at TEXT,
    UNIQUE (objective_id, ordinal)
);
CREATE TABLE binding (
    id BLOB NOT NULL PRIMARY KEY CHECK (length(id) = 16),
    run_id BLOB NOT NULL REFERENCES run(id),
    server_id BLOB,
    session_key TEXT,
    terminal_id TEXT,
    worktree_path TEXT,
    branch TEXT
, execution TEXT);
CREATE TABLE signal (
    id BLOB NOT NULL PRIMARY KEY CHECK (length(id) = 16),
    objective_id BLOB NOT NULL REFERENCES objective(id),
    kind TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    resolved_at TEXT
);
CREATE INDEX signal_objective_kind ON signal (objective_id, kind);
CREATE TABLE operation (
    id BLOB NOT NULL PRIMARY KEY CHECK (length(id) = 16),
    kind TEXT NOT NULL,
    digest TEXT NOT NULL,
    objective_id BLOB,
    result_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE event (
    seq INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    actor TEXT NOT NULL,
    objective_id BLOB,
    operation_id BLOB NOT NULL,
    kind TEXT NOT NULL,
    json TEXT NOT NULL
);
CREATE TABLE launch_intent (
    run_id BLOB NOT NULL PRIMARY KEY REFERENCES run(id),
    model TEXT NOT NULL,
    max_agents INTEGER NOT NULL CHECK (max_agents >= 1),
    worktree_path TEXT NOT NULL,
    branch TEXT NOT NULL,
    repo_root TEXT NOT NULL
, authority TEXT);
CREATE UNIQUE INDEX binding_execution ON binding(execution) WHERE execution IS NOT NULL;
CREATE TABLE mail (
    id BLOB NOT NULL PRIMARY KEY CHECK (length(id) = 16),
    thread TEXT NOT NULL,
    sender TEXT NOT NULL,
    sender_key TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX mail_thread ON mail (thread);
CREATE TABLE mail_delivery (
    mail_id BLOB NOT NULL REFERENCES mail(id),
    recipient TEXT NOT NULL,
    recipient_key TEXT NOT NULL,
    read_at TEXT,
    acked_at TEXT,
    PRIMARY KEY (mail_id, recipient_key)
);
CREATE INDEX mail_delivery_recipient ON mail_delivery (recipient_key, read_at);
CREATE TABLE mail_injected (
    mail_id BLOB NOT NULL,
    recipient_key TEXT NOT NULL,
    injected_at TEXT NOT NULL,
    PRIMARY KEY (mail_id, recipient_key),
    FOREIGN KEY (mail_id, recipient_key) REFERENCES mail_delivery (mail_id, recipient_key)
);
CREATE TABLE mail_lease (
    mail_id BLOB NOT NULL,
    recipient_key TEXT NOT NULL,
    receipt BLOB NOT NULL CHECK (length(receipt) = 16),
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (mail_id, recipient_key),
    FOREIGN KEY (mail_id, recipient_key) REFERENCES mail_delivery (mail_id, recipient_key)
);
CREATE INDEX mail_lease_receipt ON mail_lease (recipient_key, receipt);
CREATE TABLE claim (
    path TEXT NOT NULL,
    holder TEXT NOT NULL,
    holder_key TEXT NOT NULL,
    exclusive INTEGER NOT NULL CHECK (exclusive IN (0, 1)),
    fence INTEGER NOT NULL CHECK (fence >= 1),
    note TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (path, holder_key)
);
CREATE TABLE claim_fence (
    id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    next INTEGER NOT NULL CHECK (next >= 1)
);
INSERT INTO operation VALUES (X'0F000000000000000000000000000015', 'mail_send', '{"body":{"body":"Built.","from":"ci","thread":"release-1","to":["pi@7","alex","mini/pi@3"]},"kind":"mail_send"}', NULL, '{"id":"00000000000000000000000000000007","thread":"release-1","from":"ci","to":["pi@7","alex","mini/pi@3"],"body":"Built.","created_at":"2001-02-03T04:05:00Z","read_at":null,"acked_at":null}', '2001-02-03T04:05:00Z');
INSERT INTO operation VALUES (X'0F000000000000000000000000000016', 'mail_send', '{"body":{"body":"Taken.","from":"pi@7","thread":"release-1","to":["omp@8"]},"kind":"mail_send"}', NULL, '{"id":"00000000000000000000000000000008","thread":"release-1","from":"pi@7","to":["omp@8"],"body":"Taken.","created_at":"2001-02-03T04:05:04Z","read_at":null,"acked_at":null}', '2001-02-03T04:05:04Z');
INSERT INTO operation VALUES (X'0F000000000000000000000000000017', 'mail_send', '{"body":{"body":"Reserved.","from":"alex","thread":"release-1","to":["omp@8"]},"kind":"mail_send"}', NULL, '{"id":"00000000000000000000000000000009","thread":"release-1","from":"alex","to":["omp@8"],"body":"Reserved.","created_at":"2001-02-03T04:05:06Z","read_at":null,"acked_at":null}', '2001-02-03T04:05:06Z');
INSERT INTO operation VALUES (X'0F000000000000000000000000000019', 'mail_send', '{"body":{"body":"Waiting.","from":"hub/pi@7","thread":"release-1","to":["@8"]},"kind":"mail_send"}', NULL, '{"id":"0000000000000000000000000000000a","thread":"release-1","from":"hub/pi@7","to":["@8"],"body":"Waiting.","created_at":"2001-02-03T04:05:08Z","read_at":null,"acked_at":null}', '2001-02-03T04:05:08Z');
INSERT INTO event VALUES (1, '2001-02-03T04:05:00Z', 'ci', NULL, X'0F000000000000000000000000000015', 'mail_sent', '{"id":"00000000000000000000000000000007","thread":"release-1","from":"ci","to":["pi@7","alex","mini/pi@3"],"body":"Built.","created_at":"2001-02-03T04:05:00Z","read_at":null,"acked_at":null}');
INSERT INTO event VALUES (2, '2001-02-03T04:05:04Z', 'pi@7', NULL, X'0F000000000000000000000000000016', 'mail_sent', '{"id":"00000000000000000000000000000008","thread":"release-1","from":"pi@7","to":["omp@8"],"body":"Taken.","created_at":"2001-02-03T04:05:04Z","read_at":null,"acked_at":null}');
INSERT INTO event VALUES (3, '2001-02-03T04:05:06Z', 'alex', NULL, X'0F000000000000000000000000000017', 'mail_sent', '{"id":"00000000000000000000000000000009","thread":"release-1","from":"alex","to":["omp@8"],"body":"Reserved.","created_at":"2001-02-03T04:05:06Z","read_at":null,"acked_at":null}');
INSERT INTO event VALUES (4, '2001-02-03T04:05:08Z', 'hub/pi@7', NULL, X'0F000000000000000000000000000019', 'mail_sent', '{"id":"0000000000000000000000000000000a","thread":"release-1","from":"hub/pi@7","to":["@8"],"body":"Waiting.","created_at":"2001-02-03T04:05:08Z","read_at":null,"acked_at":null}');
INSERT INTO event VALUES (5, '2001-02-03T04:05:09Z', 'omp@8', NULL, X'00000000000000000000000000000001', 'claim_taken', '[{"path":"/home/u/expired","holder":"omp@8","exclusive":true,"fence":1,"note":"refactor","expires_at":4102444800}]');
INSERT INTO event VALUES (6, '2001-02-03T04:05:10Z', 'pi@7', NULL, X'00000000000000000000000000000002', 'claim_taken', '[{"path":"/home/u/proj/a","holder":"pi@7","exclusive":false,"fence":2,"note":"refactor","expires_at":4102444800},{"path":"/home/u/proj/b","holder":"pi@7","exclusive":false,"fence":2,"note":"refactor","expires_at":4102444800}]');
INSERT INTO event VALUES (7, '2001-02-03T04:05:11Z', 'mini/pi@3', NULL, X'00000000000000000000000000000003', 'claim_taken', '[{"path":"/home/u/alone","holder":"mini/pi@3","exclusive":true,"fence":3,"note":"refactor","expires_at":4102444800}]');
INSERT INTO event VALUES (8, '2001-02-03T04:05:12Z', 'alex', NULL, X'00000000000000000000000000000004', 'claim_taken', '[{"path":"/home/u/released","holder":"alex","exclusive":true,"fence":4,"note":"refactor","expires_at":4102444800}]');
INSERT INTO event VALUES (9, '2001-02-03T04:05:13Z', '@7', NULL, X'00000000000000000000000000000005', 'claim_renewed', '[{"path":"/home/u/proj/a","holder":"pi@7","exclusive":false,"fence":2,"note":"refactor","expires_at":4102444800},{"path":"/home/u/proj/b","holder":"pi@7","exclusive":false,"fence":2,"note":"refactor","expires_at":4102444800}]');
INSERT INTO event VALUES (10, '2001-02-03T04:05:13Z', 'alex', NULL, X'00000000000000000000000000000006', 'claim_released', '{"fence":4,"released":1}');
INSERT INTO mail VALUES (X'00000000000000000000000000000007', 'release-1', 'ci', 'ci', 'Built.', '2001-02-03T04:05:00Z');
INSERT INTO mail VALUES (X'00000000000000000000000000000008', 'release-1', 'pi@7', '@7', 'Taken.', '2001-02-03T04:05:04Z');
INSERT INTO mail VALUES (X'00000000000000000000000000000009', 'release-1', 'alex', 'alex', 'Reserved.', '2001-02-03T04:05:06Z');
INSERT INTO mail VALUES (X'0000000000000000000000000000000A', 'release-1', 'hub/pi@7', '@7', 'Waiting.', '2001-02-03T04:05:08Z');
INSERT INTO mail_delivery VALUES (X'00000000000000000000000000000007', 'pi@7', '@7', NULL, NULL);
INSERT INTO mail_delivery VALUES (X'00000000000000000000000000000007', 'alex', 'alex', '2001-02-03T04:05:01Z', NULL);
INSERT INTO mail_delivery VALUES (X'00000000000000000000000000000007', 'mini/pi@3', 'mini/@3', '2001-02-03T04:05:02Z', '2001-02-03T04:05:03Z');
INSERT INTO mail_delivery VALUES (X'00000000000000000000000000000008', 'omp@8', '@8', NULL, NULL);
INSERT INTO mail_delivery VALUES (X'00000000000000000000000000000009', 'omp@8', '@8', NULL, NULL);
INSERT INTO mail_delivery VALUES (X'0000000000000000000000000000000A', '@8', '@8', NULL, NULL);
INSERT INTO mail_injected VALUES (X'00000000000000000000000000000008', '@8', '2001-02-03T04:05:05Z');
INSERT INTO mail_lease VALUES (X'00000000000000000000000000000009', '@8', X'0F000000000000000000000000000018', 4102444800);
INSERT INTO claim VALUES ('/home/u/expired', 'omp@8', '@8', 1, 1, 'refactor', 1700000000, '2001-02-03T04:05:09Z');
INSERT INTO claim VALUES ('/home/u/proj/a', 'pi@7', '@7', 0, 2, 'refactor', 4102444800, '2001-02-03T04:05:10Z');
INSERT INTO claim VALUES ('/home/u/proj/b', 'pi@7', '@7', 0, 2, 'refactor', 4102444800, '2001-02-03T04:05:10Z');
INSERT INTO claim VALUES ('/home/u/alone', 'mini/pi@3', 'mini/@3', 1, 3, 'refactor', 4102444800, '2001-02-03T04:05:11Z');
INSERT INTO claim_fence VALUES (1, 4);
