export * as SessionRoots from "./root.js"

import { desc, eq } from "drizzle-orm"
import { Context, Effect, Layer, Schema } from "effect"
import path from "path"
import { createHash } from "node:crypto"
import { makeLocationNode } from "@opencode/util/effect/app-node"
import { FSUtil } from "@opencode/util/fs-util"
import { AbsolutePath } from "../schema.js"
import { Bus } from "../bus.js"
import { Database } from "../database/database.js"
import { Flag } from "../flag.js"
import { Location } from "../location.js"
import { Project } from "../project.js"
import { Reference } from "../reference.js"
import { SessionEvent } from "./event.js"
import { SessionStore } from "./store.js"
import { SessionRootStateTable } from "./root/sql.js"
import { Worktree } from "../worktree.js"
import { SessionRoot } from "@opencode/schema/session-root"
import { Session } from "@opencode/schema/session"

export const Info = SessionRoot.Info
export type Info = typeof Info.Type

export class NotFoundError extends Schema.TaggedError<NotFoundError>()("SessionRoot.NotFoundError", {
  sessionID: Schema.String,
}) {}

export class InvalidSwitchError extends Schema.TaggedError<InvalidSwitchError>()("SessionRoot.InvalidSwitchError", {
  message: Schema.String,
  rootID: Schema.optional(Schema.String),
  directory: Schema.optional(Schema.String),
}) {}

export interface ResolvedPath {
  root: Info
  directory: string
  relative: string
}

type SessionInfo = Session.Info

export interface Interface {
  readonly list: (sessionID: string) => Effect.Effect<SessionRoot.List, NotFoundError>
  readonly select: (input: SessionRoot.SwitchInput) => Effect.Effect<SessionRoot.List, NotFoundError | InvalidSwitchError>
  readonly prepareMoved: (sessionID: string, directory: string) => Effect.Effect<number>
  readonly resolveRoot: (sessionID: string, selector: string) => Effect.Effect<Info | undefined, NotFoundError>
  readonly resolvePath: (sessionID: string, path: string) => Effect.Effect<ResolvedPath | undefined, NotFoundError>
  readonly effectiveReferences: (sessionID: string) => Effect.Effect<ReadonlyArray<{ name: string; path: string; description?: string }>, NotFoundError>
}

export class Service extends Context.Service<Service, Interface>()("@opencode/SessionRoots") {}

type StoredRow = typeof SessionRootStateTable.$inferSelect

const normalize = (value: string) => {
  const trimmed = value.replace(/[\\/]+$/, "") || value
  return process.platform === "win32" ? trimmed.toLowerCase() : trimmed
}

const hash = (value: string) => createHash("sha256").update(normalize(value)).digest("hex").slice(0, 10)

function slug(value: string) {
  const cleaned = value
    .normalize("NFKD")
    .replace(/[^A-Za-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "")
  return cleaned || "root"
}

function rootKeyFor(directory: string) {
  const base = path.basename(normalize(directory)) || "root"
  return `ref-${slug(base)}-${hash(directory)}`
}

const mainDisplay = (canonical: string) => {
  const base = path.basename(normalize(canonical))
  return base || "main"
}

const layer = Layer.effect(
  Service,
  Effect.gen(function* () {
    const fs = yield* FSUtil.Service
    const bus = yield* Bus.Service
    const db = (yield* Database.Service).db
    const flags = yield* Flag.Service
    const location = yield* Location.Service
    const projects = yield* Project.Service
    const references = yield* Reference.Service
    const store = yield* SessionStore.Service
    const worktrees = yield* Worktree.Service

    const alive = (directory: string) => fs.isDir(directory).pipe(Effect.orElseSucceed(() => false))

    const revisionOf = (session: SessionInfo) => session.rootRevision ?? 0

    const rowsFor = (sessionID: string) =>
      db
        .select()
        .from(SessionRootStateTable)
        .where(eq(SessionRootStateTable.session_id, sessionID))
        .orderBy(desc(SessionRootStateTable.last_seen))
        .all()
        .pipe(Effect.orDie)

    const worktreesOf = (projectID: string) =>
      worktrees.list({ projectID: Project.ID.make(projectID) }).pipe(
        Effect.map((list) => list.map((item) => normalize(item.directory))),
        Effect.orElseSucceed(() => [] as string[]),
      )

    const historyFor = (rows: StoredRow[], rootIDs: string[], selected: string, allowed: Set<string>) =>
      Effect.gen(function* () {
        const seen = new Set<string>()
        const entries: Array<{ directory: AbsolutePath; selected: boolean; lastSeen: number }> = []
        for (const row of rows) {
          if (!rootIDs.includes(row.root_id)) continue
          const key = normalize(row.directory)
          if (seen.has(key) || !allowed.has(key)) continue
          seen.add(key)
          if (!(yield* alive(row.directory))) continue
          entries.push({
            directory: AbsolutePath.make(row.directory),
            selected: key === normalize(selected),
            lastSeen: row.last_seen,
          })
        }
        const selectedKey = normalize(selected)
        if (!seen.has(selectedKey) && allowed.has(selectedKey) && (yield* alive(selected))) {
          entries.unshift({
            directory: AbsolutePath.make(selected),
            selected: true,
            lastSeen: Date.now(),
          })
        } else if (entries.length > 0) {
          for (const entry of entries) entry.selected = normalize(entry.directory) === selectedKey
        }
        return entries
      })

    const compute = (session: SessionInfo) =>
      Effect.gen(function* () {
        const rows = yield* rowsFor(session.id)
        const localRefs = (yield* references.list())
          .filter((reference) => reference.source.type === "local" && reference.hidden !== true)
          .toSorted((left, right) => left.name.localeCompare(right.name))
        const baseCanonical = normalize(location.project.canonical)
        const resolvedRefs = yield* Effect.forEach(localRefs, (reference) =>
          Effect.gen(function* () {
            const configured = AbsolutePath.make(reference.path)
            const key = normalize(configured)
            const resolved = yield* projects.resolve(configured).pipe(Effect.orElseSucceed(() => undefined))
            const canonical = normalize(resolved?.canonical ?? configured)
            return {
              reference,
              configured: key,
              resolved,
              canonical,
              identity: canonical === baseCanonical ? "main" : `canonical:${canonical}`,
            }
          }),
        )
        const groups = new Map<string, typeof resolvedRefs>()
        for (const ref of resolvedRefs) {
          const list = groups.get(ref.identity)
          if (list) list.push(ref)
          else groups.set(ref.identity, [ref])
        }
        const mainRefs = groups.get("main") ?? []
        groups.delete("main")
        const configuredOf = (refs: typeof resolvedRefs, fallback: string) =>
          Array.from(new Set([...refs.map((ref) => ref.configured), fallback].map((value) => normalize(value))))

        const roots: Array<{
          info: SessionRoot.Info
          allowed: Set<string>
          canonical: string
          configured: string[]
        }> = []
        const mainSelected = session.location.directory
        const mainAllowed = new Set<string>([
          baseCanonical,
          normalize(mainSelected),
          ...(yield* worktreesOf(location.project.id)),
          ...mainRefs.map((ref) => ref.configured),
        ])
        const mainWorktree = normalize(mainSelected) === baseCanonical ? "main" : path.basename(normalize(mainSelected))
        const mainHistory = yield* historyFor(rows, ["main"], mainSelected, mainAllowed)
        roots.push({
          allowed: mainAllowed,
          canonical: baseCanonical,
          configured: configuredOf(mainRefs, baseCanonical),
          info: {
            rootID: "main",
            rootKey: "main",
            kind: "main",
            aliases: mainRefs.map((ref) => ref.reference.name),
            configuredDirectory: AbsolutePath.make(location.project.canonical),
            configuredDirectories: configuredOf(mainRefs, baseCanonical).map((dir) => AbsolutePath.make(dir)),
            baseDirectory: AbsolutePath.make(location.project.canonical),
            directory: AbsolutePath.make(mainSelected),
            projectID: location.project.id,
            display: mainDisplay(location.project.canonical),
            baseName: mainDisplay(location.project.canonical),
            worktreeName: mainWorktree,
            isGit: location.vcs?.type === "git",
            history: mainHistory,
          },
        })

        const usedDisplays = new Set<string>([mainDisplay(location.project.canonical)])
        for (const refs of groups.values()) {
          const first = refs[0]!
          const configured = first.configured
          const canonical = first.canonical
          const resolved = first.resolved
          const projectID = resolved?.id ?? ""
          const legacyRootIDs = refs.map((ref) => rootKeyFor(ref.configured))
          const rootID = rootKeyFor(canonical)
          const rootKey = rootID
          const allowed = new Set<string>([
            configured,
            canonical,
            ...refs.map((ref) => ref.configured),
            ...refs.map((ref) => ref.canonical),
            ...(projectID ? yield* worktreesOf(projectID) : []),
          ])
          const stored = rows.find(
            (row) => (row.root_id === rootID || legacyRootIDs.includes(row.root_id)) && row.selected,
          )
          let selected = stored?.directory ?? configured
          if (!allowed.has(normalize(selected)) || !(yield* alive(selected))) {
            selected = (yield* alive(configured))
              ? configured
              : (yield* alive(canonical))
                ? canonical
                : configured
          }
          const aliases = refs.map((ref) => ref.reference.name)
          const preferred = path.basename(canonical) || aliases[0] || "root"
          let display = preferred
          if (usedDisplays.has(display)) display = aliases[0] || preferred
          if (usedDisplays.has(display)) {
            let n = 2
            while (usedDisplays.has(`${preferred}-${n}`)) n++
            display = `${preferred}-${n}`
          }
          usedDisplays.add(display)
          const history = yield* historyFor(rows, [rootID, ...legacyRootIDs], selected, allowed)
          const selectedName = normalize(selected) === canonical ? "main" : path.basename(normalize(selected))
          roots.push({
            allowed,
            canonical,
            configured: configuredOf(refs, canonical),
            info: {
              rootID,
              rootKey,
              kind: "reference",
              aliases,
              configuredDirectory: AbsolutePath.make(configured),
              configuredDirectories: configuredOf(refs, canonical).map((dir) => AbsolutePath.make(dir)),
              baseDirectory: AbsolutePath.make(resolved?.canonical ?? configured),
              directory: AbsolutePath.make(selected),
              projectID: resolved?.id ?? Project.ID.make(projectID || ""),
              display,
              baseName: path.basename(canonical) || display,
              worktreeName: selectedName,
              isGit: resolved?.vcs?.type === "git",
              history,
            },
          })
        }
        return { revision: revisionOf(session), roots }
      })

    const sessionOf = (sessionID: string) =>
      store.get(Session.ID.make(sessionID)).pipe(
        Effect.flatMap((session) =>
          session ? Effect.succeed(session) : Effect.fail(new NotFoundError({ sessionID })),
        ),
      )

    const publishSelection = (
      sessionID: string,
      rootID: string,
      directory: string,
      revision: number,
      previousDirectory?: string,
    ) =>
      bus
        .publish(SessionEvent.RootSelectionUpdated, {
          sessionID: Session.ID.make(sessionID),
          rootID,
          directory: AbsolutePath.make(directory),
          ...(previousDirectory && normalize(previousDirectory) !== normalize(directory)
            ? { previousDirectory: AbsolutePath.make(previousDirectory) }
            : {}),
          rootRevision: revision,
        })
        .pipe(Effect.asVoid)

    const mirrorChildren = (
      sessionID: string,
      rootID: string,
      directory: string,
    ): Effect.Effect<void> =>
      Effect.gen(function* () {
        const children = yield* store.list({ parentID: Session.ID.make(sessionID) }).pipe(Effect.orElseSucceed(() => []))
        for (const child of children) {
          const childSession = yield* store.get(child.id)
          const previous = childSession
            ? (yield* compute(childSession)).roots.find((item) => item.info.rootID === rootID)?.info.directory
            : undefined
          yield* publishSelection(child.id, rootID, directory, revisionOf(child) + 1, previous)
          yield* mirrorChildren(child.id, rootID, directory)
        }
      }).pipe(Effect.catch(() => Effect.void))

    const service: Interface = Service.of({
      list: Effect.fn("SessionRoots.list")((sessionID) =>
        Effect.gen(function* () {
          const session = yield* sessionOf(sessionID)
          const computed = yield* compute(session)
          return SessionRoot.List.make({ revision: computed.revision, roots: computed.roots.map((item) => item.info) })
        }),
      ),
      select: Effect.fn("SessionRoots.select")((input) =>
        Effect.gen(function* () {
          if (!(yield* flags.enabled("worktree_roots")))
            return yield* Effect.fail(new InvalidSwitchError({ message: "Session worktree roots are disabled" }))
          const session = yield* sessionOf(input.sessionID)
          const computed = yield* compute(session)
          const found = computed.roots.find((item) => item.info.rootID === input.rootID)
          if (!found) return yield* Effect.fail(new InvalidSwitchError({ message: `Unknown root: ${input.rootID}`, rootID: input.rootID }))
          if (found.info.kind === "main")
            return yield* Effect.fail(
              new InvalidSwitchError({
                message: "Use session.move to switch the main root",
                rootID: input.rootID,
              }),
            )
          const directory = input.directory
          if (!(yield* alive(directory)))
            return yield* Effect.fail(new InvalidSwitchError({ message: `Directory does not exist: ${directory}`, rootID: input.rootID, directory }))
          if (!found.allowed.has(normalize(directory)))
            return yield* Effect.fail(
              new InvalidSwitchError({ message: `Directory is not a worktree of this root: ${directory}`, rootID: input.rootID, directory }),
            )
          const resolved = yield* projects.resolve(AbsolutePath.make(directory)).pipe(Effect.orElseSucceed(() => undefined))
          if (resolved && normalize(resolved.canonical) !== normalize(found.canonical))
            return yield* Effect.fail(
              new InvalidSwitchError({ message: `Directory belongs to another project: ${directory}`, rootID: input.rootID, directory }),
            )
          if (normalize(found.info.directory) === normalize(directory)) {
            return SessionRoot.List.make({ revision: computed.revision, roots: computed.roots.map((item) => item.info) })
          }
          const revision = revisionOf(session) + 1
          yield* publishSelection(session.id, input.rootID, directory, revision, found.info.directory)
          yield* mirrorChildren(session.id, input.rootID, directory)
          const latest = (yield* store.get(session.id)) ?? session
          const next = yield* compute(latest)
          return SessionRoot.List.make({ revision: Math.max(next.revision, revision), roots: next.roots.map((item) => item.info) })
        }),
      ),
      prepareMoved: Effect.fn("SessionRoots.prepareMoved")((sessionID) =>
        Effect.gen(function* () {
          const session = yield* store.get(Session.ID.make(sessionID))
          return (session?.rootRevision ?? 0) + 1
        }),
      ),
      resolveRoot: Effect.fn("SessionRoots.resolveRoot")((sessionID, selector) =>
        Effect.gen(function* () {
          if (!(yield* flags.enabled("worktree_roots"))) return undefined
          const roots = yield* service.list(sessionID)
          const normalized = normalize(selector)
          return roots.roots.find(
            (root) =>
              root.rootID === selector ||
              root.rootKey === selector ||
              root.aliases.includes(selector) ||
              normalize(root.configuredDirectory) === normalized ||
              root.configuredDirectories?.some((dir) => normalize(dir) === normalized) ||
              normalize(root.baseDirectory) === normalized ||
              normalize(root.directory) === normalized ||
              (selector === "main" && root.kind === "main"),
          )
        }),
      ),
      resolvePath: Effect.fn("SessionRoots.resolvePath")((sessionID, input) =>
        Effect.gen(function* () {
          const trimmed = input.startsWith("@") ? input.slice(1) : input
          const slash = trimmed.indexOf("/")
          if (slash <= 0) return undefined
          const key = trimmed.slice(0, slash)
          const relative = trimmed.slice(slash + 1)
          const root = yield* service.resolveRoot(sessionID, key)
          if (!root) return undefined
          return { root, directory: root.directory, relative }
        }),
      ),
      effectiveReferences: Effect.fn("SessionRoots.effectiveReferences")((sessionID) =>
        Effect.gen(function* () {
          const list = yield* references.list()
          if (!(yield* flags.enabled("worktree_roots")))
            return list.map((reference) => ({
              name: reference.name,
              path: reference.path,
              ...(reference.description === undefined ? {} : { description: reference.description }),
            }))
          const session = yield* sessionOf(sessionID)
          const computed = yield* compute(session)
          const map = new Map<string, string>()
          for (const item of computed.roots) {
            for (const dir of [item.info.configuredDirectory, ...(item.info.configuredDirectories ?? [])]) {
              map.set(normalize(dir), item.info.directory)
            }
            for (const dir of item.configured) map.set(dir, item.info.directory)
          }
          return list.map((reference) => ({
            name: reference.name,
            path: reference.source.type === "local" ? (map.get(normalize(reference.path)) ?? reference.path) : reference.path,
            ...(reference.description === undefined ? {} : { description: reference.description }),
          }))
        }),
      ),
    })
    return service
  }),
)

export const node = makeLocationNode({
  service: Service,
  layer,
  deps: [FSUtil.node, Bus.node, Database.node, Flag.node, Location.node, Project.node, Reference.node, SessionStore.node, Worktree.node],
})
