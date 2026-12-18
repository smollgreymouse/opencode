export * as Reference from "./reference.js"

import { makeLocationNode } from "@opencode/util/effect/app-node"
import { Context, Effect, FiberHandle, Layer, Scope, Semaphore, Stream } from "effect"
import { Reference } from "@opencode/schema/reference"
import { Global } from "@opencode/util/global"
import { Bus } from "./bus.js"
import { Location } from "./location.js"
import { Project } from "./project.js"
import { ProjectSchema } from "./project/schema.js"
import { Repository } from "./repository.js"
import { RepositoryCache } from "./repository-cache.js"
import { AbsolutePath } from "./schema.js"
import { State } from "./state.js"

export const LocalSource = Reference.LocalSource
export type LocalSource = Reference.LocalSource

export const GitSource = Reference.GitSource
export type GitSource = Reference.GitSource

export const Source = Reference.Source
export type Source = Reference.Source

export { Event } from "@opencode/schema/reference"

export const Info = Reference.Info
export type Info = Reference.Info

type Data = {
  sources: Map<string, Source>
}

type Editor = {
  add(name: string, source: Source): void
  remove(name: string): void
  list(): readonly [string, Source][]
  get(name: string): Source | undefined
}

export interface Interface extends State.Transformable<Editor> {
  readonly list: () => Effect.Effect<Info[]>
}

export class Service extends Context.Service<Service, Interface>()("@opencode/Reference") {}

const layer = Layer.effect(
  Service,
  Effect.gen(function* () {
    const global = yield* Global.Service
    const bus = yield* Bus.Service
    const cache = yield* RepositoryCache.Service
    const location = yield* Location.Service
    const project = yield* Project.Service
    const scope = yield* Scope.Scope
    const projectID = location.project.id
    let managedReferences: ReadonlyArray<ProjectSchema.ManagedReference> = yield* project.references(projectID)
    const localSource = (reference: ProjectSchema.ManagedReference): Source =>
      Reference.LocalSource.make({
        type: "local",
        path: AbsolutePath.make(reference.path),
        ...(reference.description === undefined || reference.description === ""
          ? {}
          : { description: reference.description }),
      })
    // Managed project roots are the final overlay of every assembly: they win alias collisions and
    // no transform (including plugin transforms that reload themselves) can remove or shadow them.
    const applyManaged = (sources: Map<string, Source>): Map<string, Source> => {
      if (managedReferences.length === 0) return sources
      const merged = new Map(sources)
      for (const reference of managedReferences) merged.set(reference.name, localSource(reference))
      return merged
    }
    const list = (data?: Data): Info[] =>
      Array.from(applyManaged((data ?? state.get()).sources)).flatMap(([name, source]) => {
        const info = {
          name,
          source,
          ...(source.description === undefined ? {} : { description: source.description }),
          ...(source.hidden === undefined ? {} : { hidden: source.hidden }),
        }
        if (source.type === "local") return [Info.make({ ...info, path: source.path })]
        const repository = Repository.parse(source.repository)
        if (!repository || !Repository.isRemote(repository)) return []
        if (source.branch) {
          try {
            Repository.validateBranch(source.branch)
          } catch {
            return []
          }
        }
        return [
          Info.make({
            ...info,
            path: AbsolutePath.make(Repository.cachePath(global.repos, repository, source.branch)),
          }),
        ]
      })
    const refresh = Effect.fn("Reference.refresh")(function* () {
      yield* Effect.forEach(
        list(),
        (reference) =>
          Effect.gen(function* () {
            if (reference.source.type !== "git") return
            yield* cache.ensure({
              reference: Repository.parseRemote(reference.source.repository),
              branch: reference.source.branch,
              refresh: "daily",
            })
          }).pipe(
            Effect.catchCause((cause) =>
              Effect.logWarning("failed to materialize reference", { name: reference.name, cause }),
            ),
          ),
        { concurrency: 4, discard: true },
      )
    })
    // Check independently of session activity while Git references exist; the shared cache throttles Git work daily.
    // Serialized so a concurrent add during FiberHandle.clear re-checks list() after interruption finishes.
    const polling = yield* FiberHandle.make<void, never>()
    const pollingLock = Semaphore.makeUnsafe(1)
    const syncPolling = pollingLock.withPermit(
      Effect.suspend(() =>
        list().some((reference) => reference.source.type === "git")
          ? FiberHandle.run(polling, Effect.sleep("1 hour").pipe(Effect.andThen(refresh()), Effect.forever), {
              onlyIfMissing: true,
            })
          : FiberHandle.clear(polling),
      ),
    )

    const state = State.create<Data, Editor>({
      name: "reference",
      initial: () => ({ sources: new Map() }),
      editor: (editor) => ({
        add: (name, source) => editor.sources.set(name, source),
        remove: (name) => editor.sources.delete(name),
        list: () => Array.from(applyManaged(editor.sources)),
        get: (name) => {
          const source = editor.sources.get(name)
          if (source !== undefined) return source
          const reference = managedReferences.find((item) => item.name === name)
          return reference === undefined ? undefined : localSource(reference)
        },
      }),
      notify: State.changes(list, () =>
        Effect.gen(function* () {
          yield* syncPolling
          yield* refresh().pipe(Effect.forkIn(scope))
          yield* bus.publish(Reference.Event.Updated, {})
        }),
      ),
    })

    yield* bus.subscribe(ProjectSchema.Event.Updated).pipe(
      Stream.filter((event) => event.data.id === projectID),
      Stream.runForEach((event) => {
        managedReferences = event.data.experimental?.references ?? []
        return state.reload()
      }),
      Effect.forkScoped({ startImmediately: true }),
    )

    return Service.of({
      transform: state.transform,
      reload: state.reload,
      list: Effect.fn("Reference.list")(function* () {
        return list()
      }),
    })
  }),
)

export const node = makeLocationNode({
  service: Service,
  layer,
  deps: [Global.node, Bus.node, RepositoryCache.node, Location.node, Project.node],
})
