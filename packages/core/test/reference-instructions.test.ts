import { describe, expect } from "bun:test"
import { Effect, Layer } from "effect"
import { AppNodeBuilder } from "@opencode/core/effect/app-node-builder"
import { ReferenceInstructions } from "@opencode/core/reference/instructions"
import { SessionRoots } from "@opencode/core/session/root"
import { it } from "./lib/effect"
import { readInitial, readUpdate } from "./lib/instructions"

type Effective = { name: string; path: string; description?: string }

const sessionID = "ses_reference_instructions" as never

const instructionsLayer = (list: () => Effect.Effect<Effective[]>) =>
  AppNodeBuilder.build(ReferenceInstructions.node, [
    SessionRoots.node.replace(
      Layer.mock(SessionRoots.Service, {
        effectiveReferences: () => list(),
      }),
    ),
  ])

describe("ReferenceInstructions", () => {
  it.effect("lists available references in the instructions", () =>
    Effect.gen(function* () {
      const instructions = yield* ReferenceInstructions.Service
      const generation = yield* readInitial(yield* instructions.load(sessionID))

      expect(generation.text).toContain("<available_references>")
      expect(generation.text).toContain("<name>docs</name>")
      expect(generation.text).toContain("<path>/docs</path>")
      expect(generation.text).toContain("<description>Use for product documentation</description>")
    }).pipe(
      Effect.provide(
        instructionsLayer(() =>
          Effect.succeed([{ name: "docs", path: "/docs", description: "Use for product documentation" }]),
        ),
      ),
    ),
  )

  it.effect("omits instructions when no references are available", () =>
    Effect.gen(function* () {
      const instructions = yield* ReferenceInstructions.Service
      const generation = yield* readInitial(yield* instructions.load(sessionID))
      expect(generation.text).toBe("")
    }).pipe(Effect.provide(instructionsLayer(() => Effect.succeed([])))),
  )

  it.effect("omits references without descriptions", () =>
    Effect.gen(function* () {
      const instructions = yield* ReferenceInstructions.Service
      const generation = yield* readInitial(yield* instructions.load(sessionID))
      expect(generation.text).toBe("")
    }).pipe(Effect.provide(instructionsLayer(() => Effect.succeed([{ name: "docs", path: "/docs" }])))),
  )

  it.effect("announces added, changed, and removed references in one delta", () => {
    const reference = (name: string, description: string) => ({ name, path: `/${name}`, description })
    let references: Effective[] = [reference("docs", "Use for product documentation"), reference("legacy", "Use for old code")]
    return Effect.gen(function* () {
      const instructions = yield* ReferenceInstructions.Service
      const initialized = yield* readInitial(yield* instructions.load(sessionID))

      references = [reference("docs", "Use for API documentation"), reference("examples", "Use for examples")]
      expect((yield* readUpdate(yield* instructions.load(sessionID), initialized)).text).toBe(
        [
          "New project references are available in addition to those previously listed:",
          "  <reference>",
          "    <name>examples</name>",
          "    <path>/examples</path>",
          "    <description>Use for examples</description>",
          "  </reference>",
          "The following project references have changed. Each entry replaces the previously listed reference with the same name:",
          "  <reference>",
          "    <name>docs</name>",
          "    <path>/docs</path>",
          "    <description>Use for API documentation</description>",
          "  </reference>",
          "The following project references are no longer available and must not be used: legacy.",
        ].join("\n"),
      )
    }).pipe(Effect.provide(instructionsLayer(() => Effect.succeed(references))))
  })
})
