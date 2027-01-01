import { Flag } from "@opencode/core/flag"
import { SessionRoots } from "@opencode/core/session/root"
import { InvalidRequestError, SessionNotFoundError } from "@opencode/protocol/errors"
import { Effect } from "effect"
import { HttpApiBuilder } from "effect/http-api"
import { Api } from "../api"

const disabled = () => Effect.fail(new InvalidRequestError({ message: "Session worktree roots are disabled" }))

export const SessionRootHandler = HttpApiBuilder.group(Api, "server.session-root", (handlers) =>
  handlers
    .handle("session-root.list", (ctx) =>
      Effect.gen(function* () {
        if (!(yield* Flag.enabled("worktree_roots"))) return yield* disabled()
        const data = yield* SessionRoots.Service.use((roots) => roots.list(ctx.params.sessionID)).pipe(
          Effect.catchTag("SessionRoot.NotFoundError", (error) =>
            Effect.fail(
              new SessionNotFoundError({ sessionID: ctx.params.sessionID, message: `Session not found: ${error.sessionID}` }),
            ),
          ),
        )
        return { data }
      }),
    )
    .handle("session-root.switch", (ctx) =>
      Effect.gen(function* () {
        if (!(yield* Flag.enabled("worktree_roots"))) return yield* disabled()
        const data = yield* SessionRoots.Service.use((roots) =>
          roots.select({
            sessionID: ctx.params.sessionID,
            rootID: ctx.payload.rootID,
            directory: ctx.payload.directory,
          }),
        ).pipe(
          Effect.catchTag("SessionRoot.NotFoundError", (error) =>
            Effect.fail(
              new SessionNotFoundError({ sessionID: ctx.params.sessionID, message: `Session not found: ${error.sessionID}` }),
            ),
          ),
          Effect.catchTag("SessionRoot.InvalidSwitchError", (error) =>
            Effect.fail(new InvalidRequestError({ message: error.message })),
          ),
        )
        return { data }
      }),
    ),
)
