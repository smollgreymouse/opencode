import { SessionRoot } from "@opencode/schema/session-root"
import { Session } from "@opencode/schema/session"
import { Schema } from "effect"
import { Context } from "effect"
import { HttpApiEndpoint, HttpApiGroup, HttpApiMiddleware, OpenApi } from "effect/http-api"
import { InvalidRequestError, SessionNotFoundError } from "../errors.js"

export const makeSessionRootGroup = <I extends HttpApiMiddleware.AnyId, S>(
  sessionLocationMiddleware: Context.Key<I, S>,
) =>
  HttpApiGroup.make("server.session-root")
    .add(
      HttpApiEndpoint.get("session-root.list", "/api/experimental/session-root/:sessionID", {
        params: { sessionID: Session.ID },
        success: Schema.Struct({ data: SessionRoot.List }).annotate({ identifier: "SessionRoot.Response" }),
        error: [SessionNotFoundError, InvalidRequestError],
      })
        .middleware(sessionLocationMiddleware)
        .annotateMerge(
          OpenApi.annotations({
            identifier: "experimental.session-root.list",
            summary: "List session roots",
            description:
              "Experimental: may change without compatibility guarantees. List the session's main and reference roots with selected directories and session worktree history.",
          }),
        ),
    )
    .add(
      HttpApiEndpoint.post("session-root.switch", "/api/experimental/session-root/:sessionID/switch", {
        params: { sessionID: Session.ID },
        payload: Schema.Struct({
          rootID: SessionRoot.RootID,
          directory: SessionRoot.Info.fields.directory,
        }).annotate({ identifier: "SessionRoot.SwitchPayload" }),
        success: Schema.Struct({ data: SessionRoot.List }).annotate({ identifier: "SessionRoot.Response" }),
        error: [SessionNotFoundError, InvalidRequestError],
      })
        .middleware(sessionLocationMiddleware)
        .annotateMerge(
          OpenApi.annotations({
            identifier: "experimental.session-root.switch",
            summary: "Switch an extra root's worktree",
            description:
              "Experimental: may change without compatibility guarantees. Select a worktree directory for an extra reference root. The main root switches with session.move.",
          }),
        ),
    )
    .annotateMerge(OpenApi.annotations({ title: "session-root", description: "Session root and worktree selection routes." }))
