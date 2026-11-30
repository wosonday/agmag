-- v8: trigram full-text index for agm log --grep (bundled SQLite 3.54 is built with FTS5).
CREATE VIRTUAL TABLE IF NOT EXISTS actions_fts USING fts5(
    kind, target, detail, content='actions', content_rowid='id', tokenize='trigram');
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    kind, to_t, text, content='messages', content_rowid='id', tokenize='trigram');
CREATE TRIGGER IF NOT EXISTS actions_fts_ai AFTER INSERT ON actions BEGIN
    INSERT INTO actions_fts(rowid, kind, target, detail) VALUES (new.id, new.kind, new.target, new.detail);
END;
CREATE TRIGGER IF NOT EXISTS actions_fts_ad AFTER DELETE ON actions BEGIN
    INSERT INTO actions_fts(actions_fts, rowid, kind, target, detail)
        VALUES ('delete', old.id, old.kind, old.target, old.detail);
END;
CREATE TRIGGER IF NOT EXISTS actions_fts_au AFTER UPDATE OF kind, target, detail ON actions BEGIN
    INSERT INTO actions_fts(actions_fts, rowid, kind, target, detail)
        VALUES ('delete', old.id, old.kind, old.target, old.detail);
    INSERT INTO actions_fts(rowid, kind, target, detail) VALUES (new.id, new.kind, new.target, new.detail);
END;
CREATE TRIGGER IF NOT EXISTS messages_fts_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, kind, to_t, text) VALUES (new.id, new.kind, new.to_t, new.text);
END;
CREATE TRIGGER IF NOT EXISTS messages_fts_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, kind, to_t, text)
        VALUES ('delete', old.id, old.kind, old.to_t, old.text);
END;
CREATE TRIGGER IF NOT EXISTS messages_fts_au AFTER UPDATE OF kind, to_t, text ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, kind, to_t, text)
        VALUES ('delete', old.id, old.kind, old.to_t, old.text);
    INSERT INTO messages_fts(rowid, kind, to_t, text) VALUES (new.id, new.kind, new.to_t, new.text);
END;
INSERT INTO actions_fts(actions_fts) VALUES ('rebuild');
INSERT INTO messages_fts(messages_fts) VALUES ('rebuild');
