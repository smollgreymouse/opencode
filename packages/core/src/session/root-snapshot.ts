//! Extra-root snapshot capture for Last Turn diffs. Each directory is snapshotted
//! through its own Location (`Snapshot.Service`), while the main session directory keeps the
//! existing start/end pair on the assistant message.

import { Effect } from "effect"
import { AbsolutePath } from "../schema.js"
import { Flag } from "../flag.js"
import { Location } from "../location.js"
import { LocationServiceMap } from "../location-service-map.js"
import { SessionRoots } from "./root.js"
import { Snapshot } from "../snapshot.js"

type RootInfo = {
  readonly rootID: string
  readonly directory: string
  readonly configuredDirectories?: ReadonlyArray<string>
}

export type RootSnapshots = Record<string, Snapshot.RootSnapshot[]>

const normalize = (value: string) => {
  const trimmed = value.replace(/[\\/]+$/, "") || value
  return process.platform === "win32" ? trimmed.toLowerCase() : trimmed
}

export const rootCaptureTargets = (roots: ReadonlyArray<RootInfo>) => {
  const main = roots.find((root) => root.rootID === "main")
  const seen = new Set<string>()
  if (main) seen.add(normalize(main.directory))
  const targets: Array<{ rootID: string; directory: string }> = []
  for (const root of roots) {
    for (const raw of [root.directory, ...(root.configuredDirectories ?? [])]) {
      const directory = normalize(raw)
      if (!directory || seen.has(directory)) continue
      seen.add(directory)
      targets.push({ rootID: root.rootID, directory })
    }
  }
  return targets
}

export const captureDirectories = (
  locations: LocationServiceMap.Interface,
  targets: ReadonlyArray<{ rootID: string; directory: string }>,
  kind: "start" | "end",
  base?: RootSnapshots,
): Effect.Effect<RootSnapshots | undefined> => {
  if (targets.length === 0) return Effect.succeed<RootSnapshots | undefined>(undefined)
  return Effect.forEach(
    targets,
    (target): Effect.Effect<{ rootID: string; directory: string; snapshot?: Snapshot.ID }> =>
      Effect.gen(function* () {
        const ref = Location.Ref.make({ directory: AbsolutePath.make(target.directory) })
        const snapshot = yield* Effect.gen(function* () {
          const service = yield* Snapshot.Service
          return yield* service.capture()
        }).pipe(Effect.provide(locations.get(ref)), Effect.orElseSucceed(() => undefined))
        return { ...target, snapshot }
      }),
    { concurrency: 4 },
  ).pipe(
    Effect.map((captured) => {
      const out: RootSnapshots = {}
      for (const item of captured) {
        if (!item.snapshot) continue
        const previous = base?.[item.rootID]?.find((entry) => normalize(entry.directory) === item.directory)
        const entry: Snapshot.RootSnapshot = {
          directory: AbsolutePath.make(item.directory),
          start: kind === "start" ? item.snapshot : previous?.start,
          end: kind === "end" ? item.snapshot : previous?.end,
        }
        const list = (out[item.rootID] ??= [])
        list.push(entry)
      }
      return Object.keys(out).length > 0 ? out : undefined
    }),
  )
}

export const captureSessionRoots = (
  sessionID: string,
  locations: LocationServiceMap.Interface,
  flags?: Flag.Interface,
  rootsService?: SessionRoots.Interface,
): Effect.Effect<RootSnapshots | undefined> =>
  Effect.gen(function* () {
    if (!flags || !rootsService) return undefined
    if (!(yield* flags.enabled("turn_diff_extra_roots"))) return undefined
    const list = yield* rootsService.list(sessionID).pipe(Effect.orElseSucceed(() => undefined))
    if (!list) return undefined
    const targets = rootCaptureTargets(list.roots)
    if (targets.length === 0) return undefined
    return (yield* captureDirectories(locations, targets, "start")) ?? undefined
  })

export const captureRootEnds = (
  roots: RootSnapshots,
  locations: LocationServiceMap.Interface,
): Effect.Effect<RootSnapshots | undefined> => {
  const keyed = Object.entries(roots).flatMap(([rootID, entries]) =>
    entries.map((entry) => ({ rootID, directory: entry.directory })),
  )
  return captureDirectories(locations, keyed, "end", roots)
}
