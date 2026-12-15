-- Version 20: Home agent chat threads and turns. `chat_threads`: multi-turn conversations on Home, newest updated
-- first (`pinned` threads sort first when listed). `chat_turns`: each user ask and assistant reply in order (`seq`
-- from 0), storing JSON blobs for composer mentions, action cards (with per-card pending/accepted/rejected/undone
-- state and undo tokens), skipped parts, clarifying questions, and the master id shown in the Desk preview if any.
CREATE TABLE chat_threads (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    pinned INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX chat_threads_updated ON chat_threads (updated_at DESC);

CREATE TABLE chat_turns (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL REFERENCES chat_threads (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    ask TEXT NOT NULL,
    mentions_json TEXT NOT NULL,
    agent TEXT NOT NULL,
    model TEXT NOT NULL,
    latency_ms INTEGER NOT NULL,
    reply TEXT NOT NULL,
    actions_json TEXT NOT NULL,
    skipped_json TEXT NOT NULL,
    questions_json TEXT NOT NULL,
    preview_master_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (thread_id, seq)
);
CREATE INDEX chat_turns_thread ON chat_turns (thread_id, seq);
