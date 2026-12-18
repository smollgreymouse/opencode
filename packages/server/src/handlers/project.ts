import { Location } from "@opencode/core/location"
import { LocationServiceMap } from "@opencode/core/location-service-map"
import { Project } from "@opencode/core/project"
import { Reference } from "@opencode/core/reference"
import { InvalidRequestError, ProjectNotFoundError } from "@opencode/protocol/errors"
import { AbsolutePath } from "@opencode/schema/schema"
import { FSUtil } from "@opencode/util/fs-util"
import { Effect } from "effect"
import { HttpApiBuilder } from "effect/http-api"
import path from "node:path"
import { Api } from "../api"

export const ProjectHandler = HttpApiBuilder.group(Api, "server.project", (handlers) =>
  Effect.gen(function* () {
    const fs = yield* FSUtil.Service
    const locations = yield* LocationServiceMap.Service
    return handlers
      .handle("project.list", (ctx) => Project.Service.use((project) => project.list(ctx.query)))
      .handle(
        "project.update",
        Effect.fnUntraced(function* (ctx) {
          const project = yield* Project.Service
          const references = ctx.payload.experimental?.references
          if (references !== undefined) {
            const existing = (yield* project.list({ archived: true })).find(
              (item) => item.id === ctx.params.projectID,
            )
            if (!existing) {
              return yield* Effect.fail(
                new ProjectNotFoundError({
                  projectID: ctx.params.projectID,
                  message: `Project not found: ${ctx.params.projectID}`,
                }),
              )
            }
            const oldManaged = new Set((existing.experimental?.references ?? []).map((item) => item.name))
            const services = locations.get(Location.Ref.make({ directory: AbsolutePath.make(existing.canonical) }))
            const merged = yield* Reference.Service.pipe(
              Effect.flatMap((reference) => reference.list()),
              Effect.provide(services),
              Effect.catch(() => Effect.succeed([] as ReadonlyArray<{ name: string }>)),
            )
            const reserved = new Set(merged.filter((item) => !oldManaged.has(item.name)).map((item) => item.name))
            const seen = new Set<string>()
            for (const [index, entry] of references.entries()) {
              const nameField = `experimental.references.${index}.name`
              const pathField = `experimental.references.${index}.path`
              if (!entry.name || /[\/\s`,]/.test(entry.name)) {
                return yield* Effect.fail(
                  new InvalidRequestError({
                    message: `Invalid reference alias: ${JSON.stringify(entry.name)}`,
                    kind: "invalid_alias",
                    field: nameField,
                  }),
                )
              }
              if (seen.has(entry.name) || reserved.has(entry.name)) {
                return yield* Effect.fail(
                  new InvalidRequestError({
                    message: `Reference alias already exists: ${entry.name}`,
                    kind: "duplicate_alias",
                    field: nameField,
                  }),
                )
              }
              seen.add(entry.name)
              if (!path.isAbsolute(entry.path)) {
                return yield* Effect.fail(
                  new InvalidRequestError({
                    message: `Reference path must be absolute: ${entry.path}`,
                    kind: "invalid_path",
                    field: pathField,
                  }),
                )
              }
              const exists = yield* fs.isDir(entry.path).pipe(Effect.orElseSucceed(() => false))
              if (!exists) {
                return yield* Effect.fail(
                  new InvalidRequestError({
                    message: `Reference path is not an existing directory: ${entry.path}`,
                    kind: "missing_directory",
                    field: pathField,
                  }),
                )
              }
            }
          }
          return yield* project.update({ ...ctx.payload, projectID: ctx.params.projectID }).pipe(
            Effect.mapError(
              () =>
                new ProjectNotFoundError({
                  projectID: ctx.params.projectID,
                  message: `Project not found: ${ctx.params.projectID}`,
                }),
            ),
          )
        }),
      )
  }),
)
