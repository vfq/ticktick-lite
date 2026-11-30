CREATE TABLE "tags" (
    "id" TEXT NOT NULL,
    "name" TEXT NOT NULL,
    "color" TEXT,
    PRIMARY KEY ("id")
);
-- #[toasty::breakpoint]
CREATE UNIQUE INDEX "index_tags_by_name" ON "tags" ("name");
-- #[toasty::breakpoint]
CREATE TABLE "task_tags" (
    "task_id" TEXT NOT NULL,
    "tag_id" TEXT NOT NULL,
    PRIMARY KEY ("task_id", "tag_id")
);
-- #[toasty::breakpoint]
CREATE TABLE "settings" (
    "key" TEXT NOT NULL,
    "value" TEXT NOT NULL,
    PRIMARY KEY ("key")
);
-- #[toasty::breakpoint]
CREATE TABLE "pomodoro_sessions" (
    "id" TEXT NOT NULL,
    "task_id" TEXT,
    "kind" TEXT NOT NULL,
    "planned_secs" BIGINT NOT NULL,
    "actual_secs" BIGINT NOT NULL,
    "started_at" BIGINT NOT NULL,
    "ended_at" BIGINT,
    "finished" BOOLEAN NOT NULL,
    PRIMARY KEY ("id")
);
-- #[toasty::breakpoint]
CREATE INDEX "index_pomodoro_sessions_by_task_id" ON "pomodoro_sessions" ("task_id");
-- #[toasty::breakpoint]
CREATE TABLE "vaults" (
    "id" TEXT NOT NULL,
    "name" TEXT NOT NULL,
    "color" TEXT,
    "sort_order" BIGINT NOT NULL,
    "created_at" BIGINT NOT NULL,
    PRIMARY KEY ("id")
);
-- #[toasty::breakpoint]
CREATE TABLE "tasks" (
    "id" TEXT NOT NULL,
    "vault_id" TEXT NOT NULL,
    "title" TEXT NOT NULL,
    "note" TEXT,
    "priority" BIGINT NOT NULL,
    "status" TEXT NOT NULL,
    "due_at" BIGINT,
    "completed_at" BIGINT,
    "sort_order" BIGINT NOT NULL,
    "created_at" BIGINT NOT NULL,
    "updated_at" BIGINT NOT NULL,
    PRIMARY KEY ("id")
);
-- #[toasty::breakpoint]
CREATE INDEX "index_tasks_by_vault_id" ON "tasks" ("vault_id");
