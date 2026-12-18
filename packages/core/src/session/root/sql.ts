import { integer, primaryKey, sqliteTable, text } from "drizzle-orm/sqlite-core"
import { absoluteColumn } from "../../database/path.js"
import type { SessionRoot } from "@opencode/schema/session-root"
import { SessionTable } from "../sql.js"

export const SessionRootStateTable = sqliteTable(
  "session_root_state",
  {
    session_id: text()
      .$type<string>()
      .notNull()
      .references(() => SessionTable.id, { onDelete: "cascade" }),
    root_id: text().$type<SessionRoot.RootID>().notNull(),
    directory: absoluteColumn().notNull(),
    selected: integer({ mode: "boolean" }).notNull().default(false),
    last_seen: integer().notNull(),
  },
  (table) => [primaryKey({ columns: [table.session_id, table.root_id, table.directory] })],
)
