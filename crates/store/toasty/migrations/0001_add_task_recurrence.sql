ALTER TABLE "tasks" ADD COLUMN "repeat_rule" TEXT;
-- #[toasty::breakpoint]
ALTER TABLE "tasks" ADD COLUMN "series_id" TEXT;
-- #[toasty::breakpoint]
ALTER TABLE "tasks" ADD COLUMN "occurrence_index" BIGINT;
-- #[toasty::breakpoint]
CREATE INDEX "index_tasks_by_series_id" ON "tasks" ("series_id");
-- #[toasty::breakpoint]
CREATE UNIQUE INDEX IF NOT EXISTS "index_tasks_series_occ" ON "tasks" ("series_id", "occurrence_index") WHERE "series_id" IS NOT NULL;
