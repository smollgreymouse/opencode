import path from "node:path"
import { $ } from "bun"
import { expect } from "bun:test"
import { Effect, Schedule } from "effect"
import { initRepo } from "../../core/test/fixture/git"
import { tmpdirScoped } from "../../core/test/fixture/tmpdir"
import { it } from "../../core/test/lib/effect"
import { makeRequest } from "./fixture/interactions"
import { serveRoutes } from "./fixture/routes"

const server = (configDirectory: string) =>
  serveRoutes(
    {
      app: { version: "test", channel: "latest" },
      database: { path: ":memory:" },
      config: {
        directory: configDirectory,
        project: true,
        claude: false,
        content: JSON.stringify({ experimental: { worktree_roots: true } }),
      },
      fs: { filewatcher: false },
      models: { fetch: false },
    },
    [],
  )

type Root = {
  rootID: string
  rootKey: string
  kind: string
  aliases: string[]
  configuredDirectory: string
  baseDirectory: string
  directory: string
  display: string
  baseName: string
  worktreeName?: string
  isGit: boolean
  history: Array<{ directory: string; selected: boolean; lastSeen: number }>
}

type ListBody = { data: { revision: number; roots: Root[] } }

const waitForRoots = (request: ReturnType<typeof makeRequest>, sessionID: string, predicate: (body: ListBody) => boolean) =>
  request(`/api/experimental/session-root/${sessionID}`).pipe(
    Effect.repeat({
      schedule: Schedule.spaced("20 millis"),
      until: (response) => response.status === 200 && predicate(response.body as ListBody),
    }),
    Effect.timeout("5 seconds"),
    Effect.map((response) => response.body as ListBody),
  )

it.live("lists session roots and switches an extra root's worktree with mirrored children", () =>
  Effect.gen(function* () {
    const tmp = yield* tmpdirScoped()
    const configDir = path.join(tmp.path, "config")
    const api = yield* server(configDir)
    const request = makeRequest(api.handler)
    const projectDir = path.join(tmp.path, "project")
    const docsRepo = path.join(tmp.path, "docs-repo")
    const docsLinked = path.join(tmp.path, "docs-linked")
    yield* Effect.promise(async () => {
      await Bun.$`mkdir -p ${projectDir} ${docsRepo} ${configDir}`
      await initRepo(projectDir)
      await initRepo(docsRepo)
      await Bun.write(path.join(projectDir, "opencode.json"), JSON.stringify({ references: { shared: docsRepo } }))
      await $`git worktree add --detach ${docsLinked} HEAD`.cwd(docsRepo).quiet()
    })
    const docsLocation = yield* request(`/api/location?location%5Bdirectory%5D=${encodeURIComponent(docsRepo)}`)
    expect(docsLocation.status).toBe(200)
    const docsID = (docsLocation.body as { project: { id: string } }).project.id
    const refreshed = yield* request("/api/worktree/refresh", { body: { projectID: docsID } })
    expect(refreshed.status).toBe(204)

    const created = yield* request("/api/session", { body: { location: { directory: projectDir } } })
    expect(created.status).toBe(200)
    const parent = (created.body as { data: { id: string; rootRevision?: number } }).data
    expect(parent.rootRevision).toBe(1)
    const childCreated = yield* request("/api/session", { body: { parentID: parent.id } })
    expect(childCreated.status).toBe(200)
    const childID = (childCreated.body as { data: { id: string } }).data.id

    const initial = yield* waitForRoots(
      request,
      parent.id,
      (body) =>
        body.data.roots.length === 2 &&
        body.data.roots.some((root) => root.kind === "reference" && root.aliases.includes("shared")),
    )
    expect(initial.data.revision).toBe(1)
    const main = initial.data.roots.find((root) => root.kind === "main")!
    expect(main).toMatchObject({
      rootID: "main",
      rootKey: "main",
      directory: projectDir,
      display: path.basename(projectDir),
      baseName: path.basename(projectDir),
      isGit: true,
    })
    const reference = initial.data.roots.find((root) => root.kind === "reference")!
    expect(reference).toMatchObject({
      rootID: reference.rootKey,
      configuredDirectory: docsRepo,
      directory: docsRepo,
      aliases: ["shared"],
      baseName: path.basename(docsRepo),
      isGit: true,
    })
    expect(reference.rootKey).toStartWith("ref-")
    expect(reference.history).toContainEqual(expect.objectContaining({ directory: docsRepo, selected: true }))

    const mainSwitch = yield* request(`/api/experimental/session-root/${parent.id}/switch`, {
      body: { rootID: "main", directory: docsLinked },
    })
    expect(mainSwitch.status).toBe(400)

    const unknownRoot = yield* request(`/api/experimental/session-root/${parent.id}/switch`, {
      body: { rootID: "missing", directory: docsLinked },
    })
    expect(unknownRoot.status).toBe(400)

    const missingDirectory = yield* request(`/api/experimental/session-root/${parent.id}/switch`, {
      body: { rootID: reference.rootID, directory: path.join(tmp.path, "missing") },
    })
    expect(missingDirectory.status).toBe(400)

    const wrongDirectory = yield* request(`/api/experimental/session-root/${parent.id}/switch`, {
      body: { rootID: reference.rootID, directory: projectDir },
    })
    expect(wrongDirectory.status).toBe(400)

    const switched = yield* request(`/api/experimental/session-root/${parent.id}/switch`, {
      body: { rootID: reference.rootID, directory: docsLinked },
    })
    expect(switched.status).toBe(200)
    const after = switched.body as ListBody
    expect(after.data.revision).toBe(2)
    const selected = after.data.roots.find((root) => root.rootID === reference.rootID)!
    expect(selected.directory).toBe(docsLinked)
    expect(selected.worktreeName).toBe(path.basename(docsLinked))
    expect(selected.history.map((entry) => entry.directory)).toEqual([docsLinked, docsRepo])
    expect(selected.history.find((entry) => entry.directory === docsLinked)?.selected).toBe(true)
    expect(selected.history.find((entry) => entry.directory === docsRepo)?.selected).toBe(false)
    expect(after.data.roots.find((root) => root.kind === "main")?.directory).toBe(projectDir)

    const noop = yield* request(`/api/experimental/session-root/${parent.id}/switch`, {
      body: { rootID: reference.rootID, directory: docsLinked },
    })
    expect(noop.status).toBe(200)
    expect((noop.body as ListBody).data.revision).toBe(2)

    const session = yield* request(`/api/session/${parent.id}`)
    expect((session.body as { data: { rootRevision?: number } }).data.rootRevision).toBe(2)

    const child = yield* waitForRoots(
      request,
      childID,
      (body) => body.data.roots.some((root) => root.directory === docsLinked),
    )
    expect(child.data.revision).toBe(2)
    expect(child.data.roots.find((root) => root.rootID === reference.rootID)?.directory).toBe(docsLinked)

    const missingSession = yield* request("/api/experimental/session-root/ses_missing")
    expect(missingSession.status).toBe(404)
  }).pipe(Effect.scoped),
)
