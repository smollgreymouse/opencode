import type { SessionRoot } from "@opencode/schema/session-root"
import type { Effect } from "effect"

export interface RootsDomain {
  readonly list: (sessionID: string) => Effect.Effect<SessionRoot.List, string>
  readonly select: (input: SessionRoot.SwitchInput) => Effect.Effect<SessionRoot.List, string>
  readonly resolveRoot: (sessionID: string, selector: string) => Effect.Effect<SessionRoot.Info | undefined, string>
}
