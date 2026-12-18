import path from "node:path"
import { expect } from "bun:test"
import { Effect, Schedule } from "effect"
import { tmpdirScoped } from "../../core/test/fixture/tmpdir"
import { it } from "../../core/test/lib/effect"
import { makeRequest } from "./fixture/interactions"
import { serveRoutes } from "./fixture/routes"

const server = () =>
  serveRoutes(
    {
      database: { path: ":memory:" },
      config: { project: true, claude: false },
      fs: { filewatcher: false },
      models: { fetch: false },
    },
    [],
  )

it.live("manages project reference roots through project.update and reference.list", () =>
  Effect.gen(function* () {
    const api = yield* server()
    const request = makeRequest(api.handler)
    const tmp = yield* tmpdirScoped()
    const projectDir = path.join(tmp.path, "project")
    const docsDir = path.join(tmp.path, "docs")
    const qaDir = path.join(tmp.path, "qa")
    yield* Effect.promise(async () => {
      await Bun.$`mkdir -p ${projectDir} ${docsDir} ${qaDir}`
      await Bun.write(path.join(projectDir, "opencode.json"), JSON.stringify({ references: { shared: docsDir } }))
    })
    const locationQuery = `location%5Bdirectory%5D=${encodeURIComponent(projectDir)}`
    const location = yield* request(`/api/location?${locationQuery}`)
    expect(location.status).toBe(200)
    const projectID = (location.body as { project: { id: string } }).project.id
    yield* request(`/api/reference?${locationQuery}`).pipe(
      Effect.repeat({
        schedule: Schedule.spaced("20 millis"),
        until: (response) => {
          const data = (response.body as { data?: Array<{ name: string; path: string }> }).data ?? []
          return data.some((reference) => reference.name === "shared" && reference.path === docsDir)
        },
      }),
      Effect.timeout("5 seconds"),
    )

    const invalidAlias = yield* request(`/api/project/${projectID}`, {
      method: "PATCH",
      body: { experimental: { references: [{ name: "bad alias", path: docsDir }] } },
    })
    expect(invalidAlias.status).toBe(400)

    const missingDir = yield* request(`/api/project/${projectID}`, {
      method: "PATCH",
      body: { experimental: { references: [{ name: "missing", path: path.join(tmp.path, "missing") }] } },
    })
    expect(missingDir.status).toBe(400)

    const duplicate = yield* request(`/api/project/${projectID}`, {
      method: "PATCH",
      body: {
        experimental: {
          references: [
            { name: "docs", path: docsDir },
            { name: "docs", path: qaDir },
          ],
        },
      },
    })
    expect(duplicate.status).toBe(400)

    const collision = yield* request(`/api/project/${projectID}`, {
      method: "PATCH",
      body: { experimental: { references: [{ name: "shared", path: qaDir }] } },
    })
    expect(collision.status).toBe(400)

    const saved = yield* request(`/api/project/${projectID}`, {
      method: "PATCH",
      body: {
        experimental: {
          references: [
            { name: "docs", path: docsDir, description: "Managed docs" },
            { name: "qa", path: qaDir },
          ],
        },
      },
    })
    expect(saved.status).toBe(200)
    expect(saved.body).toMatchObject({
      experimental: { references: [{ name: "docs", path: docsDir }, { name: "qa", path: qaDir }] },
    })

    const refs = yield* request(`/api/reference?${locationQuery}`).pipe(
      Effect.repeat({
        schedule: Schedule.spaced("20 millis"),
        until: (response) => {
          const data = (response.body as { data?: Array<{ name: string; path: string }> }).data ?? []
          return data.some((reference) => reference.name === "docs" && reference.path === docsDir)
        },
      }),
      Effect.timeout("5 seconds"),
    )
    const data = (refs.body as { data: Array<{ name: string; path: string; description?: string }> }).data
    expect(data).toContainEqual(expect.objectContaining({ name: "docs", path: docsDir, description: "Managed docs" }))
    expect(data).toContainEqual(expect.objectContaining({ name: "qa", path: qaDir }))
    expect(data).toContainEqual(expect.objectContaining({ name: "shared", path: docsDir }))

    const cleared = yield* request(`/api/project/${projectID}`, {
      method: "PATCH",
      body: { experimental: { references: [] } },
    })
    expect(cleared.status).toBe(200)
    expect((cleared.body as { experimental?: unknown }).experimental).toBeUndefined()
    const after = yield* request(`/api/reference?${locationQuery}`).pipe(
      Effect.repeat({
        schedule: Schedule.spaced("20 millis"),
        until: (response) => {
          const list = (response.body as { data?: Array<{ name: string; path: string }> }).data ?? []
          return list.some((reference) => reference.name === "shared" && reference.path === docsDir) && list.every((reference) => reference.name !== "qa")
        },
      }),
      Effect.timeout("5 seconds"),
    )
    const afterData = (after.body as { data: Array<{ name: string; path: string }> }).data
    expect(afterData).toContainEqual(expect.objectContaining({ name: "shared", path: docsDir }))
    expect(afterData.some((reference) => reference.name === "docs")).toBe(false)
    expect(afterData.some((reference) => reference.name === "qa")).toBe(false)
  }),
)
