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
INSERT INTO objective VALUES (X'00000000000000000000000000000001', 'phux', 1, 'phux/1', 'It''s task 1', '', 'done', 3, '2001-02-03T04:05:00Z', '2001-02-03T04:05:02Z', 0);
INSERT INTO objective VALUES (X'00000000000000000000000000000002', 'phux', 2, 'phux/2', 'It''s task 2', '', 'working', 2, '2001-02-03T04:05:00Z', '2001-02-03T04:05:03Z', 0);
INSERT INTO objective VALUES (X'00000000000000000000000000000003', 'phux', 3, 'phux/3', 'It''s task 3', '', 'queued', 2, '2001-02-03T04:05:00Z', '2001-02-03T04:05:04Z', 0);
INSERT INTO objective VALUES (X'00000000000000000000000000000004', 'phux', 4, 'phux/4', 'It''s task 4', '', 'needs_you', 2, '2001-02-03T04:05:00Z', '2001-02-03T04:05:05Z', 0);
INSERT INTO objective VALUES (X'00000000000000000000000000000005', 'phux', 5, 'phux/5', 'It''s task 5', '', 'done_unchecked', 2, '2001-02-03T04:05:00Z', '2001-02-03T04:05:06Z', 0);
INSERT INTO objective VALUES (X'00000000000000000000000000000006', 'phux', 6, 'phux/6', 'It''s task 6', '', 'failed', 3, '2001-02-03T04:05:00Z', '2001-02-03T04:05:08Z', 1);
INSERT INTO objective VALUES (X'00000000000000000000000000000007', 'phux', 7, 'phux/7', 'It''s task 7', 'Two
lines', 'todo', 2, '2001-02-03T04:05:00Z', '2001-02-03T04:05:08Z', 0);
INSERT INTO alias_counter VALUES ('phux', 7);
INSERT INTO run VALUES (X'00000000000000000000000000000008', X'00000000000000000000000000000001', 1, 'omp', 'ended', '2001-02-03T04:05:01Z', '2001-02-03T04:05:02Z');
INSERT INTO run VALUES (X'00000000000000000000000000000009', X'00000000000000000000000000000002', 1, 'omp', 'running', '2001-02-03T04:05:03Z', NULL);
INSERT INTO run VALUES (X'0000000000000000000000000000000A', X'00000000000000000000000000000003', 1, 'omp', 'queued', '2001-02-03T04:05:04Z', NULL);
INSERT INTO binding VALUES (X'0000000000000000000000000000000B', X'00000000000000000000000000000008', NULL, 'aebagbafaydqqcikbmga2dqpca', '7', '/home/u/proj-1', 'mission/1-task', '{"authority":"aebagbafaydqqcikbmga2dqpca","resource":"aebagbafaydqqcikbmga2dqbca","activation":1,"instance":"abababababababababababababababab"}');
INSERT INTO binding VALUES (X'0000000000000000000000000000000C', X'00000000000000000000000000000009', NULL, 'aebagbafaydqqcikbmga2dqpca', '7', '/home/u/proj-2', 'mission/2-task', '{"authority":"aebagbafaydqqcikbmga2dqpca","resource":"aebagbafaydqqcikbmga2dqcca","activation":1,"instance":"abababababababababababababababab"}');
INSERT INTO signal VALUES (X'0000000000000000000000000000000D', X'00000000000000000000000000000004', 'credential_lost', 'the grant is gone', '2001-02-03T04:05:05Z', NULL);
INSERT INTO operation VALUES (X'0F000000000000000000000000000001', 'add', '{"body":{"description":"","repo":"phux","title":"It''s task 1"},"kind":"add"}', X'00000000000000000000000000000001', '{"id":"00000000000000000000000000000001","alias":"phux/1","repo":"phux","title":"It''s task 1","description":"","state":"todo","revision":1,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:00Z"}', '2001-02-03T04:05:00Z');
INSERT INTO operation VALUES (X'0F000000000000000000000000000002', 'add', '{"body":{"description":"","repo":"phux","title":"It''s task 2"},"kind":"add"}', X'00000000000000000000000000000002', '{"id":"00000000000000000000000000000002","alias":"phux/2","repo":"phux","title":"It''s task 2","description":"","state":"todo","revision":1,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:00Z"}', '2001-02-03T04:05:00Z');
INSERT INTO operation VALUES (X'0F00000000000000000000000000000B', 'start', '{"body":{"agent_kind":"omp","alias":"phux/1","branch":"mission/1-task","expected_revision":1,"max_agents":1,"model":"model-1","repo_root":"/home/u/proj","worktree_path":"/home/u/proj-1","authority":"aebagbafaydqqcikbmga2dqpca"},"kind":"start"}', X'00000000000000000000000000000001', '{"objective":{"id":"00000000000000000000000000000001","alias":"phux/1","repo":"phux","title":"It''s task 1","description":"","state":"working","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:01Z"},"agent_kind":"omp","model":"model-1","run_id":"00000000000000000000000000000008","ordinal":1,"run_state":"running","disposition":"started","queue_position":null,"binding":{"session_key":"aebagbafaydqqcikbmga2dqpca","session":"1-task","terminal_id":"7","execution":{"authority":"aebagbafaydqqcikbmga2dqpca","resource":"aebagbafaydqqcikbmga2dqbca","activation":1,"instance":"abababababababababababababababab"},"worktree_path":"/home/u/proj-1","branch":"mission/1-task","tab_title":"#1 Task"}}', '2001-02-03T04:05:01Z');
INSERT INTO operation VALUES (X'0F00000000000000000000000000000C', 'state', '{"body":{"alias":"phux/1","event_kind":"objective_state","expected_revision":2,"state":"done"},"kind":"state"}', X'00000000000000000000000000000001', '{"id":"00000000000000000000000000000001","alias":"phux/1","repo":"phux","title":"It''s task 1","description":"","state":"done","revision":3,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:02Z"}', '2001-02-03T04:05:02Z');
INSERT INTO operation VALUES (X'0F00000000000000000000000000000D', 'start', '{"body":{"agent_kind":"omp","alias":"phux/2","branch":"mission/2-task","expected_revision":1,"max_agents":1,"model":"model-1","repo_root":"/home/u/proj","worktree_path":"/home/u/proj-2","authority":"aebagbafaydqqcikbmga2dqpca"},"kind":"start"}', X'00000000000000000000000000000002', '{"objective":{"id":"00000000000000000000000000000002","alias":"phux/2","repo":"phux","title":"It''s task 2","description":"","state":"working","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:03Z"},"agent_kind":"omp","model":"model-1","run_id":"00000000000000000000000000000009","ordinal":1,"run_state":"running","disposition":"started","queue_position":null,"binding":{"session_key":"aebagbafaydqqcikbmga2dqpca","session":"2-task","terminal_id":"7","execution":{"authority":"aebagbafaydqqcikbmga2dqpca","resource":"aebagbafaydqqcikbmga2dqcca","activation":1,"instance":"abababababababababababababababab"},"worktree_path":"/home/u/proj-2","branch":"mission/2-task","tab_title":"#2 Task"}}', '2001-02-03T04:05:03Z');
INSERT INTO operation VALUES (X'0F00000000000000000000000000000E', 'start', '{"body":{"agent_kind":"omp","alias":"phux/3","branch":"mission/3-task","expected_revision":1,"max_agents":1,"model":"model-1","repo_root":"/home/u/proj","worktree_path":"/home/u/proj-3","authority":"aebagbafaydqqcikbmga2dqpca"},"kind":"start"}', X'00000000000000000000000000000003', '{"objective":{"id":"00000000000000000000000000000003","alias":"phux/3","repo":"phux","title":"It''s task 3","description":"","state":"queued","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:04Z"},"agent_kind":"omp","model":"model-1","run_id":"0000000000000000000000000000000a","ordinal":1,"run_state":"queued","disposition":"queued","queue_position":1,"binding":null}', '2001-02-03T04:05:04Z');
INSERT INTO operation VALUES (X'0F00000000000000000000000000000F', 'signal', '{"body":{"alias":"phux/4","body":"the grant is gone","expected_revision":1,"kind":"credential_lost"},"kind":"signal"}', X'00000000000000000000000000000004', '{"id":"00000000000000000000000000000004","alias":"phux/4","repo":"phux","title":"It''s task 4","description":"","state":"needs_you","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:05Z"}', '2001-02-03T04:05:05Z');
INSERT INTO operation VALUES (X'0F000000000000000000000000000010', 'state', '{"body":{"alias":"phux/5","event_kind":"objective_state","expected_revision":1,"state":"done_unchecked"},"kind":"state"}', X'00000000000000000000000000000005', '{"id":"00000000000000000000000000000005","alias":"phux/5","repo":"phux","title":"It''s task 5","description":"","state":"done_unchecked","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:06Z"}', '2001-02-03T04:05:06Z');
INSERT INTO operation VALUES (X'0F000000000000000000000000000011', 'state', '{"body":{"alias":"phux/6","event_kind":"objective_state","expected_revision":1,"state":"failed"},"kind":"state"}', X'00000000000000000000000000000006', '{"id":"00000000000000000000000000000006","alias":"phux/6","repo":"phux","title":"It''s task 6","description":"","state":"failed","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:07Z"}', '2001-02-03T04:05:07Z');
INSERT INTO operation VALUES (X'0F000000000000000000000000000012', 'archive', '{"body":{"alias":"phux/6","expected_revision":2},"kind":"archive"}', X'00000000000000000000000000000006', '{"id":"00000000000000000000000000000006","alias":"phux/6","repo":"phux","title":"It''s task 6","description":"","state":"failed","revision":3,"archived":true,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:08Z"}', '2001-02-03T04:05:08Z');
INSERT INTO operation VALUES (X'0F000000000000000000000000000013', 'edit', '{"body":{"alias":"phux/7","description":"Two\nlines","expected_revision":1,"title":null},"kind":"edit"}', X'00000000000000000000000000000007', '{"id":"00000000000000000000000000000007","alias":"phux/7","repo":"phux","title":"It''s task 7","description":"Two\nlines","state":"todo","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:08Z"}', '2001-02-03T04:05:08Z');
INSERT INTO event VALUES (1, '2001-02-03T04:05:00Z', 'phux-tui', X'00000000000000000000000000000001', X'0F000000000000000000000000000001', 'objective_created', '{"id":"00000000000000000000000000000001","alias":"phux/1","repo":"phux","title":"It''s task 1","description":"","state":"todo","revision":1,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:00Z"}');
INSERT INTO event VALUES (2, '2001-02-03T04:05:00Z', 'phux-tui', X'00000000000000000000000000000002', X'0F000000000000000000000000000002', 'objective_created', '{"id":"00000000000000000000000000000002","alias":"phux/2","repo":"phux","title":"It''s task 2","description":"","state":"todo","revision":1,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:00Z"}');
INSERT INTO event VALUES (8, '2001-02-03T04:05:01Z', 'phux-tui', X'00000000000000000000000000000001', X'0F00000000000000000000000000000B', 'run_started', '{"objective":{"id":"00000000000000000000000000000001","alias":"phux/1","repo":"phux","title":"It''s task 1","description":"","state":"working","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:01Z"},"agent_kind":"omp","model":"model-1","run_id":"00000000000000000000000000000008","ordinal":1,"run_state":"running","disposition":"started","queue_position":null,"binding":{"session_key":"aebagbafaydqqcikbmga2dqpca","session":"1-task","terminal_id":"7","execution":{"authority":"aebagbafaydqqcikbmga2dqpca","resource":"aebagbafaydqqcikbmga2dqbca","activation":1,"instance":"abababababababababababababababab"},"worktree_path":"/home/u/proj-1","branch":"mission/1-task","tab_title":"#1 Task"}}');
INSERT INTO event VALUES (9, '2001-02-03T04:05:02Z', 'keeper', X'00000000000000000000000000000001', X'0F00000000000000000000000000000C', 'objective_state', '{"id":"00000000000000000000000000000001","alias":"phux/1","repo":"phux","title":"It''s task 1","description":"","state":"done","revision":3,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:02Z"}');
INSERT INTO event VALUES (10, '2001-02-03T04:05:03Z', 'phux-tui', X'00000000000000000000000000000002', X'0F00000000000000000000000000000D', 'run_started', '{"objective":{"id":"00000000000000000000000000000002","alias":"phux/2","repo":"phux","title":"It''s task 2","description":"","state":"working","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:03Z"},"agent_kind":"omp","model":"model-1","run_id":"00000000000000000000000000000009","ordinal":1,"run_state":"running","disposition":"started","queue_position":null,"binding":{"session_key":"aebagbafaydqqcikbmga2dqpca","session":"2-task","terminal_id":"7","execution":{"authority":"aebagbafaydqqcikbmga2dqpca","resource":"aebagbafaydqqcikbmga2dqcca","activation":1,"instance":"abababababababababababababababab"},"worktree_path":"/home/u/proj-2","branch":"mission/2-task","tab_title":"#2 Task"}}');
INSERT INTO event VALUES (11, '2001-02-03T04:05:04Z', 'phux-tui', X'00000000000000000000000000000003', X'0F00000000000000000000000000000E', 'run_started', '{"objective":{"id":"00000000000000000000000000000003","alias":"phux/3","repo":"phux","title":"It''s task 3","description":"","state":"queued","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:04Z"},"agent_kind":"omp","model":"model-1","run_id":"0000000000000000000000000000000a","ordinal":1,"run_state":"queued","disposition":"queued","queue_position":1,"binding":null}');
INSERT INTO event VALUES (12, '2001-02-03T04:05:05Z', 'keeper', X'00000000000000000000000000000004', X'0F00000000000000000000000000000F', 'signal_raised', '{"id":"00000000000000000000000000000004","alias":"phux/4","repo":"phux","title":"It''s task 4","description":"","state":"needs_you","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:05Z"}');
INSERT INTO event VALUES (13, '2001-02-03T04:05:06Z', 'keeper', X'00000000000000000000000000000005', X'0F000000000000000000000000000010', 'objective_state', '{"id":"00000000000000000000000000000005","alias":"phux/5","repo":"phux","title":"It''s task 5","description":"","state":"done_unchecked","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:06Z"}');
INSERT INTO event VALUES (14, '2001-02-03T04:05:07Z', 'keeper', X'00000000000000000000000000000006', X'0F000000000000000000000000000011', 'objective_state', '{"id":"00000000000000000000000000000006","alias":"phux/6","repo":"phux","title":"It''s task 6","description":"","state":"failed","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:07Z"}');
INSERT INTO event VALUES (15, '2001-02-03T04:05:08Z', 'phux-tui', X'00000000000000000000000000000006', X'0F000000000000000000000000000012', 'objective_archived', '{"id":"00000000000000000000000000000006","alias":"phux/6","repo":"phux","title":"It''s task 6","description":"","state":"failed","revision":3,"archived":true,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:08Z"}');
INSERT INTO event VALUES (16, '2001-02-03T04:05:08Z', 'phux-tui', X'00000000000000000000000000000007', X'0F000000000000000000000000000013', 'objective_updated', '{"id":"00000000000000000000000000000007","alias":"phux/7","repo":"phux","title":"It''s task 7","description":"Two\nlines","state":"todo","revision":2,"archived":false,"created_at":"2001-02-03T04:05:00Z","updated_at":"2001-02-03T04:05:08Z"}');
INSERT INTO launch_intent VALUES (X'00000000000000000000000000000008', 'model-1', 1, '/home/u/proj-1', 'mission/1-task', '/home/u/proj', 'aebagbafaydqqcikbmga2dqpca');
INSERT INTO launch_intent VALUES (X'00000000000000000000000000000009', 'model-1', 1, '/home/u/proj-2', 'mission/2-task', '/home/u/proj', 'aebagbafaydqqcikbmga2dqpca');
INSERT INTO launch_intent VALUES (X'0000000000000000000000000000000A', 'model-1', 1, '/home/u/proj-3', 'mission/3-task', '/home/u/proj', 'aebagbafaydqqcikbmga2dqpca');
