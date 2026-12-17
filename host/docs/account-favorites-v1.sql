-- Alinko 账号收藏 · 独立本机 SQLite 库草案。仅供空库演练。
-- 每个数据根、账号、集合独立建库。生产启动和存量 userdata.db 均不加载此文件。
PRAGMA foreign_keys = ON;
BEGIN;

CREATE TABLE library_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    account_key TEXT NOT NULL,
    collection_id TEXT NOT NULL,
    replica_id TEXT NOT NULL,
    schema_version INTEGER NOT NULL CHECK (schema_version = 1),
    generation INTEGER NOT NULL CHECK (generation > 0),
    applied_seq INTEGER NOT NULL DEFAULT 0 CHECK (applied_seq >= 0),
    applied_commit TEXT,
    CHECK ((applied_seq = 0) = (applied_commit IS NULL))
) STRICT;

-- 用户可见的工作副本含尚未发送的本地修改。value_json 对应 item 的完整 value。
CREATE TABLE favorite_item (
    id TEXT PRIMARY KEY CHECK (length(id) > 0),
    rev TEXT NOT NULL,
    value_json TEXT NOT NULL CHECK (json_valid(value_json) AND json_type(value_json) = 'object'),
    kind TEXT GENERATED ALWAYS AS (json_extract(value_json, '$.kind')) STORED NOT NULL,
    CHECK (length(kind) > 0 AND json_type(value_json, '$.kind') IS 'text'),
    CHECK (json_type(value_json, '$.payloadVersion') IS 'integer'
           AND json_extract(value_json, '$.payloadVersion') > 0),
    CHECK (json_type(value_json, '$.payload') IS 'object')
) STRICT;

-- home 是归属位置，folder_id 为 NULL 表示无归属目录。link 是额外展示位置。
-- 写入者提交前另验每项恰有一个 home、父项类型、子图无环和资源完整性。
CREATE TABLE favorite_position (
    id TEXT PRIMARY KEY CHECK (length(id) > 0),
    rev TEXT NOT NULL,
    item_id TEXT NOT NULL REFERENCES favorite_item(id) DEFERRABLE INITIALLY DEFERRED,
    folder_id TEXT REFERENCES favorite_item(id) DEFERRABLE INITIALLY DEFERRED,
    role TEXT NOT NULL CHECK (role IN ('home', 'link')),
    rank TEXT NOT NULL COLLATE BINARY CHECK (
        length(rank) = 32 AND rank NOT GLOB '*[^0-9a-f]*'
    ),
    extensions_json TEXT NOT NULL DEFAULT '{}' CHECK (
        json_valid(extensions_json) AND json_type(extensions_json) = 'object'
    ),
    CHECK (folder_id IS NULL OR folder_id <> item_id),
    CHECK (role = 'home' OR folder_id IS NOT NULL),
    UNIQUE (folder_id, item_id)
) STRICT;
CREATE UNIQUE INDEX one_home ON favorite_position(item_id) WHERE role = 'home';
CREATE INDEX positions_by_folder ON favorite_position(folder_id, rank, id);
CREATE INDEX positions_by_item ON favorite_position(item_id);

-- 仅保存已应用的远端基线。SQL NULL 是显式删除留下的墓碑，缺行表示未知。
CREATE TABLE sync_base (
    object_type TEXT NOT NULL,
    object_id TEXT NOT NULL,
    rev TEXT NOT NULL,
    seq INTEGER NOT NULL CHECK (seq > 0),
    value_json TEXT CHECK (value_json IS NULL OR
        (json_valid(value_json) AND json_type(value_json) = 'object')),
    PRIMARY KEY (object_type, object_id)
) STRICT;

-- 一次用户操作一行。发送前锁定完整请求和密文依赖，收到自己的增量后出队。
CREATE TABLE sync_outbox (
    local_seq INTEGER PRIMARY KEY AUTOINCREMENT,
    edit_id TEXT NOT NULL UNIQUE,
    edits_json TEXT NOT NULL CHECK (
        json_valid(edits_json) AND json_type(edits_json) = 'array'
        AND json_array_length(edits_json) > 0
    ),
    attempt_id TEXT UNIQUE,
    request_bytes BLOB,
    receipt_seq INTEGER CHECK (receipt_seq > 0),
    CHECK ((attempt_id IS NULL) = (request_bytes IS NULL)),
    CHECK (receipt_seq IS NULL OR attempt_id IS NOT NULL)
) STRICT;
CREATE UNIQUE INDEX one_in_flight ON sync_outbox((1)) WHERE attempt_id IS NOT NULL;

-- 可恢复的本地冲突。保留原命令、共同基线和双方数据直到用户解决。
CREATE TABLE sync_conflict (
    edit_id TEXT PRIMARY KEY,
    reason TEXT NOT NULL,
    detail_json TEXT NOT NULL CHECK (json_valid(detail_json) AND json_type(detail_json) = 'object')
) STRICT;

-- 资源以集合内 ID 查找。缓存位置和用户选定的本机路径只在本机解析。
CREATE TABLE asset_cache (
    asset_id TEXT PRIMARY KEY,
    manifest_json TEXT NOT NULL CHECK (json_valid(manifest_json) AND json_type(manifest_json) = 'object'),
    state TEXT NOT NULL CHECK (state IN ('missing', 'staged', 'ready', 'failed')),
    relative_path TEXT,
    CHECK (state <> 'ready' OR length(coalesce(relative_path, '')) > 0)
) STRICT;

-- plan_json 保存冻结的源修订、对象映射、快照及上传进度。发布前先持久化请求。
CREATE TABLE import_job (
    import_id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL,
    phase TEXT NOT NULL CHECK (phase IN ('planned', 'staged', 'publishing', 'published', 'active')),
    plan_json TEXT NOT NULL CHECK (json_valid(plan_json) AND json_type(plan_json) = 'object'),
    attempt_id TEXT UNIQUE,
    request_bytes BLOB,
    receipt_seq INTEGER CHECK (receipt_seq > 0),
    CHECK ((attempt_id IS NULL) = (request_bytes IS NULL)),
    CHECK ((phase IN ('publishing', 'published', 'active')) = (attempt_id IS NOT NULL)),
    CHECK ((phase IN ('published', 'active')) = (receipt_seq IS NOT NULL))
) STRICT;
CREATE UNIQUE INDEX one_import_at_a_time ON import_job((1)) WHERE phase <> 'active';

COMMIT;
