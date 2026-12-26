export * as SessionRoot from "./session-root.js"

import { Schema } from "effect"
import { AbsolutePath, NonNegativeInt, optional } from "./schema.js"
import { Project } from "./project.js"
import { SessionID } from "./session-id.js"

export const RootID = Schema.String.annotate({ identifier: "SessionRoot.RootID" })
export type RootID = typeof RootID.Type

export const RootKey = Schema.String.annotate({ identifier: "SessionRoot.RootKey" })
export type RootKey = typeof RootKey.Type

export const Kind = Schema.Literals(["main", "reference"])
export type Kind = typeof Kind.Type

export const HistoryEntry = Schema.Struct({
  directory: AbsolutePath,
  selected: Schema.Boolean,
  lastSeen: Schema.Number,
}).annotate({ identifier: "SessionRoot.HistoryEntry" })
export type HistoryEntry = typeof HistoryEntry.Type

export const Info = Schema.Struct({
  rootID: RootID,
  rootKey: RootKey,
  kind: Kind,
  aliases: Schema.Array(Schema.String),
  configuredDirectory: AbsolutePath,
  configuredDirectories: Schema.Array(AbsolutePath).pipe(optional),
  baseDirectory: AbsolutePath,
  directory: AbsolutePath,
  projectID: Project.ID,
  display: Schema.String,
  baseName: Schema.String,
  worktreeName: optional(Schema.String),
  isGit: Schema.Boolean,
  history: Schema.Array(HistoryEntry),
}).annotate({ identifier: "SessionRoot.Info" })
export type Info = typeof Info.Type

export const List = Schema.Struct({
  revision: NonNegativeInt,
  roots: Schema.Array(Info),
}).annotate({ identifier: "SessionRoot.List" })
export type List = typeof List.Type

export const SwitchInput = Schema.Struct({
  sessionID: SessionID,
  rootID: RootID,
  directory: AbsolutePath,
}).annotate({ identifier: "SessionRoot.SwitchInput" })
export type SwitchInput = typeof SwitchInput.Type
