export * as SessionDiff from "./diff.js"

import { and, asc, desc, eq, gt, lt, sql } from "drizzle-orm"
import { Context, Effect, Schema } from "effect"
import { Location } from "@opencode/schema/location"
import type { FileDiff } from "@opencode/schema/file-diff"
import { Database } from "../database/database.js"
import { LocationServiceMap } from "../location-service-map.js"
import { AbsolutePath } from "../schema.js"
import { Snapshot } from "../snapshot.js"
import { PATCH_CONTEXT_LINES } from "../vcs/patch.js"
import { MessageNotFoundError } from "./error.js"
import { SessionMessage } from "./message.js"
import { SessionSchema } from "./schema.js"
import { SessionMessageTable } from "./sql.js"
import { captureRootEnds, type RootSnapshots } from "./root-snapshot.js"

export class TurnRangeError extends Schema.TaggedError<TurnRangeError>()("Session.TurnRangeError", {
  sessionID: SessionSchema.ID,
  field: Schema.Literals(["from", "to"]),
  message: Schema.String,
}) {}

export interface RootDiff {
  readonly rootID: string
  readonly display: string
  readonly directory: AbsolutePath
  readonly files: readonly FileDiff.Info[]
}

export interface TurnDiff {
  readonly files: readonly FileDiff.Info[]
  readonly roots?: readonly RootDiff[]
}

const decodeLocation = Schema.decodeUnknownSync(Schema.fromJsonString(Location.Ref))

/**
 * Diff the files changed by the turn containing a user message. A turn runs from
 * the first prompt after the Session was last idle until the next idle marker, so
 * prompts steered in while it was busy belong to the same turn; `to` extends the
 * range through the turn containing a later user message. Compares the range's
 * first recorded start snapshot with its last recorded end snapshot; only a step
 * still running in the active Session compares against the working copy. Like VCS
 * diffs, an omitted `context` yields full-file patches.
 *
 * A Session without any idle marker predates them, so its prompts span until the
 * next user message instead.
 *
 * Snapshot trees live in the repository of the Location that captured them, so a
 * range spanning a location switch is rejected rather than diffed wrongly.
 */
export const turn = Effect.fn("SessionDiff.turn")(function* (
  db: Database.Interface["db"],
  locations: Context.Service.Shape<typeof LocationServiceMap.Service>,
  input: {
    readonly session: SessionSchema.Info
    /** The process is currently executing this Session. */
    readonly active: boolean
    readonly from?: SessionMessage.ID
    readonly to?: SessionMessage.ID
    readonly context?: number
    readonly extraRoots?: boolean
    readonly roots?: ReadonlyArray<{ readonly rootID: string; readonly display: string }>
  },
) {
  const sessionID = input.session.id
  // Selecting only seq lets the (session_id, type, seq) index answer these without reading message rows,
  // which can be megabytes each. Matching the requested IDs here with OR would scan the whole Session.
  const boundaries = (type: "user" | "idle") =>
    db
      .select({ seq: SessionMessageTable.seq })
      .from(SessionMessageTable)
      .where(and(eq(SessionMessageTable.session_id, sessionID), eq(SessionMessageTable.type, type)))
      .orderBy(asc(SessionMessageTable.seq))
      .all()
      .pipe(
        Effect.map((rows) => rows.map((row) => row.seq)),
        Effect.orDie,
      )
  const users = yield* boundaries("user")
  const markers = yield* boundaries("idle")
  const resolve = Effect.fnUntraced(function* (field: "from" | "to", id: SessionMessage.ID) {
    const row = yield* db
      .select({ id: SessionMessageTable.id, type: SessionMessageTable.type, seq: SessionMessageTable.seq })
      .from(SessionMessageTable)
      .where(and(eq(SessionMessageTable.id, id), eq(SessionMessageTable.session_id, sessionID)))
      .get()
      .pipe(Effect.orDie)
    if (!row) return yield* new MessageNotFoundError({ sessionID, messageID: id })
    if (row.type !== "user")
      return yield* new TurnRangeError({ sessionID, field, message: `Message ${id} is not a user message` })
    return row
  })
  const anchor = input.from
    ? yield* resolve("from", input.from)
    : yield* db
        .select({ id: SessionMessageTable.id, seq: SessionMessageTable.seq })
        .from(SessionMessageTable)
        .where(and(eq(SessionMessageTable.session_id, sessionID), eq(SessionMessageTable.type, "user")))
        .orderBy(desc(SessionMessageTable.seq))
        .limit(1)
        .get()
        .pipe(Effect.orDie)
  if (!anchor) return []
  const last = input.to ? yield* resolve("to", input.to) : anchor
  if (last.seq < anchor.seq)
    return yield* new TurnRangeError({ sessionID, field: "to", message: `Message ${last.id} precedes ${anchor.id}` })
  // Without any marker, history predates idle markers and a prompt's turn ends at the next prompt.
  const legacy = markers.length === 0
  // The turn opens with the first prompt after the previous idle marker; the anchor itself is the latest candidate.
  const opened = markers.findLast((seq) => seq < anchor.seq) ?? -1
  const start = legacy ? anchor.seq : (users.find((seq) => seq > opened) ?? anchor.seq)
  const end = legacy ? users.find((seq) => seq > last.seq) : markers.find((seq) => seq > last.seq)
  const steps = yield* db
    .select({
      seq: SessionMessageTable.seq,
      start: sql<string | null>`json_extract(${SessionMessageTable.data}, '$.snapshot.start')`,
      end: sql<string | null>`json_extract(${SessionMessageTable.data}, '$.snapshot.end')`,
      roots: sql<string | null>`json_extract(${SessionMessageTable.data}, '$.snapshot.roots')`,
      completed: sql<number | null>`json_extract(${SessionMessageTable.data}, '$.time.completed')`,
    })
    .from(SessionMessageTable)
    .where(
      and(
        eq(SessionMessageTable.session_id, sessionID),
        eq(SessionMessageTable.type, "assistant"),
        gt(SessionMessageTable.seq, start),
        end === undefined ? undefined : lt(SessionMessageTable.seq, end),
      ),
    )
    .orderBy(asc(SessionMessageTable.seq))
    .all()
    .pipe(Effect.orDie)
  const first = steps[0]
  const final = steps[steps.length - 1]
  const from = steps.find((step) => step.start)?.start
  if (!first || !final || !from) return []
  const switches = yield* db
    .select({
      seq: SessionMessageTable.seq,
      location: sql<string>`json_extract(${SessionMessageTable.data}, '$.location')`,
      previous: sql<string | null>`json_extract(${SessionMessageTable.data}, '$.previous.location')`,
    })
    .from(SessionMessageTable)
    .where(and(eq(SessionMessageTable.session_id, sessionID), eq(SessionMessageTable.type, "location-switched")))
    .orderBy(asc(SessionMessageTable.seq))
    .all()
    .pipe(Effect.orDie)
  if (switches.some((row) => row.seq > first.seq && row.seq < final.seq))
    return yield* new TurnRangeError({ sessionID, field: "to", message: "Turn range spans a location change" })
  const before = switches.findLast((row) => row.seq < first.seq)?.location
  const after = switches.find((row) => row.seq > first.seq)?.previous
  const location = before ? decodeLocation(before) : after ? decodeLocation(after) : input.session.location
  const recorded = steps.findLast((step) => step.end)?.end
  const pairs = new Map<
    string,
    { rootID: string; directory: string; start?: string; end?: string }
  >()
  for (const step of steps) {
    if (!step.roots) continue
    const parsed = (() => {
      try {
        return JSON.parse(step.roots) as Record<
          string,
          Array<{ directory?: string; start?: string; end?: string }>
        >
      } catch {
        return undefined
      }
    })()
    if (!parsed) continue
    for (const [rootID, entries] of Object.entries(parsed)) {
      if (!Array.isArray(entries)) continue
      for (const entry of entries) {
        if (!entry?.directory) continue
        const key = `${rootID}\u0000${entry.directory}`
        const pair = pairs.get(key) ?? { rootID, directory: entry.directory }
        if (entry.start && !pair.start) pair.start = entry.start
        if (entry.end) pair.end = entry.end
        pairs.set(key, pair)
      }
    }
  }
  return yield* Effect.gen(function* () {
    const snapshot = yield* Snapshot.Service
    const running = input.active && final.completed === null
    const to = running ? ((yield* snapshot.capture()) ?? recorded) : recorded
    if (!to) return input.extraRoots ? ({ files: [] } satisfies TurnDiff) : []
    const files = yield* snapshot.diff({
      from: Snapshot.ID.make(from),
      to: Snapshot.ID.make(to),
      context: input.context ?? PATCH_CONTEXT_LINES,
    })
    if (!input.extraRoots) return files
    if (running) {
      const starts: RootSnapshots = {}
      for (const pair of pairs.values()) {
        if (!pair.start) continue
        const list = (starts[pair.rootID] ??= [])
        list.push({ directory: AbsolutePath.make(pair.directory), start: Snapshot.ID.make(pair.start) })
      }
      const ends = yield* captureRootEnds(starts, locations)
      if (ends) {
        for (const pair of pairs.values()) {
          const found = ends[pair.rootID]?.find((entry) => String(entry.directory) === pair.directory)
          if (found?.end) pair.end = found.end
        }
      }
    }
    const roots: RootDiff[] = []
    for (const pair of pairs.values()) {
      if (!pair.start || !pair.end) continue
      const rootFiles = yield* Effect.gen(function* () {
        const service = yield* Snapshot.Service
        return yield* service.diff({
          from: Snapshot.ID.make(pair.start!),
          to: Snapshot.ID.make(pair.end!),
          context: input.context ?? PATCH_CONTEXT_LINES,
        })
      }).pipe(
        Effect.provide(locations.get(Location.Ref.make({ directory: AbsolutePath.make(pair.directory) }))),
        Effect.orElseSucceed(() => undefined),
      )
      if (rootFiles?.length) {
        const display =
          pair.rootID === "main"
            ? pair.directory.split(/[\\/]/).filter(Boolean).pop() ?? "main"
            : input.roots?.find((root) => root.rootID === pair.rootID)?.display ?? pair.rootID
        roots.push({ rootID: pair.rootID, display, directory: AbsolutePath.make(pair.directory), files: rootFiles })
      }
    }
    return { files, ...(roots.length ? { roots } : {}) } satisfies TurnDiff
  }).pipe(Effect.provide(locations.get(location)))
})
