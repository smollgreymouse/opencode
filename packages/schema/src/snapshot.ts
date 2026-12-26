export * as Snapshot from "./snapshot.js"

import { Schema } from "effect"
import { AbsolutePath, RelativePath, optional } from "./schema.js"

export const ID = Schema.String.pipe(Schema.brand("Snapshot.ID"), Schema.annotate({ identifier: "Snapshot.ID" }))
export type ID = typeof ID.Type

export const RootSnapshot = Schema.Struct({
  directory: AbsolutePath,
  start: ID.pipe(optional),
  end: ID.pipe(optional),
  files: Schema.Array(RelativePath).pipe(optional),
}).annotate({ identifier: "Snapshot.RootSnapshot" })
export type RootSnapshot = typeof RootSnapshot.Type
