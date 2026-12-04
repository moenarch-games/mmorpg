import { browserStorage, errorMessage } from "../page-shell";
import type { AccountSignIn } from "../session/account-signin";
import { selectAccountCharacter } from "./account-character";
import type { ArenaWorld, PracticeWorld } from "./battle-royale/world";
import type { LocalWorld } from "./local-world";
import type { ZoneServer } from "./online-config";
import type { ScenarioChoice, ScenarioSource } from "./scenario-source";
import type { JoinCharacter, ZoneWorld } from "./world-source";

/** A prepared route and its source. It can sit on the selection screen without having joined. */
export type SessionTarget =
  | { kind: "local"; world: LocalWorld }
  | { kind: "online"; world: ZoneWorld; server: ZoneServer; account: AccountSignIn | null }
  | ({ kind: "arena"; server: ZoneServer } & ArenaWorld)
  | ({ kind: "practice" } & PracticeWorld)
  | { kind: "scenario"; world: ZoneWorld; source: ScenarioSource; area: number | null; choice: ScenarioChoice };

type Resettable = Extract<SessionTarget, { kind: "practice" | "scenario" }>;
type Attempt = { readonly target: SessionTarget; readonly abort: AbortController };
type ActiveSession =
  | { readonly phase: "selection"; readonly failure: string | null }
  | ({ readonly phase: "joining"; readonly step: "admission" | "source" } & Attempt)
  | ({ readonly phase: "preparing" } & Attempt)
  | { readonly phase: "active"; readonly target: SessionTarget }
  | { readonly phase: "resetting"; readonly target: Resettable };

type SessionHost = {
  start(target: SessionTarget): void;
  initializeView(target: SessionTarget, signal: AbortSignal): Promise<void>;
  prepare(target: SessionTarget, signal: AbortSignal): Promise<void>;
  showWorld(target: SessionTarget): void;
  leaveView(): void;
  resumeView(target: SessionTarget): void;
  showSelection(): void;
  changed(): void;
};

const LOOK_SENT_PREFIX = "mmorpg.appearance-sent.v1.";
const hexOf = (bytes: Uint8Array) => Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");

function unsentLook(character: JoinCharacter): Uint8Array | null {
  if (!character.look) { return null; }
  try {
    return browserStorage()?.getItem(LOOK_SENT_PREFIX + character.id) === hexOf(character.look) ? null : character.look;
  } catch {
    return character.look;
  }
}

function markLookSent(id: string, look: Uint8Array): void {
  try { browserStorage()?.setItem(LOOK_SENT_PREFIX + id, hexOf(look)); } catch { /* sent again next time */ }
}

/** Owns admission, first-frame preparation and release of the one browser session. */
export class WorldSession {
  #state: ActiveSession = { phase: "selection", failure: null };

  constructor(private readonly host: SessionHost) {}

  get state(): ActiveSession { return this.#state; }

  get active(): SessionTarget | null {
    return this.#state.phase === "active" ? this.#state.target : null;
  }

  /** Preparing has already entered the source, so renderer recovery can reattach its view. */
  get joined(): SessionTarget | null {
    return this.#state.phase === "preparing" || this.#state.phase === "active" || this.#state.phase === "resetting"
      ? this.#state.target : null;
  }

  clearFailure(): void {
    if (this.#state.phase === "selection" && this.#state.failure !== null) {
      this.#state = { phase: "selection", failure: null };
    }
  }

  async enter(target: SessionTarget, character: JoinCharacter): Promise<void> {
    if (this.#state.phase !== "selection") { return; }
    const abort = new AbortController();
    const { signal } = abort;
    const world = target.world;
    this.#state = { phase: "joining", target, abort, step: "admission" };
    let stage = "";
    try {
      this.host.start(target);
      this.host.changed();
      const account = target.kind === "online" ? target.account : null;
      // This call stays on the entry click's stack so the browser allows the sign-in popup.
      if (account) { await account.prepare(signal); }
      signal.throwIfAborted();

      stage = "Could not prepare the world: ";
      await this.host.initializeView(target, signal);
      signal.throwIfAborted();

      stage = "Could not enter the world: ";
      const accountChoice = target.kind === "online" && account
        ? await selectAccountCharacter(account, target.server, character, signal) : null;
      signal.throwIfAborted();
      let look = character.look;
      if (target.kind === "online") {
        if (!accountChoice) {
          look = unsentLook(character);
        } else if (accountChoice.accountCharacter !== null) {
          look = null;
        }
      }
      this.#state = { phase: "joining", target, abort, step: "source" };
      const { look: _savedLook, ...choice } = character;
      await world.source.join({ ...choice, ...accountChoice, ...(look ? { look } : {}) });
      signal.throwIfAborted();
      if (target.kind === "online" && !accountChoice && look) { markLookSent(character.id, look); }

      stage = "Could not prepare the world: ";
      this.#state = { phase: "preparing", target, abort };
      this.host.changed();
      await this.host.prepare(target, signal);
      signal.throwIfAborted();

      this.host.showWorld(target);
      this.#state = { phase: "active", target };
    } catch (error) {
      const state = this.#state;
      if ((state.phase !== "joining" && state.phase !== "preparing") || state.abort !== abort) { return; }
      if (!signal.aborted) { console.error(error); }
      const failure = signal.aborted ? errorMessage(signal.reason) : stage + errorMessage(error);
      const attached = state.phase === "preparing";
      const hasSource = attached || state.step === "source";
      // Cancel has already released a source whose admission was in flight.
      this.#backToSelection(hasSource && !signal.aborted ? this.#release(target, failure) : failure, attached ? "attached" : "selection");
    }
  }

  /** Cancels admission or preparation. A retry waits until pending source work has unwound. */
  cancel(failure = "Entry was cancelled."): void {
    const state = this.#state;
    if ((state.phase !== "joining" && state.phase !== "preparing") || state.abort.signal.aborted) { return; }
    state.abort.abort(new Error(failure));
    if (state.phase === "preparing") {
      this.#backToSelection(this.#release(state.target, failure), "attached");
    } else if (state.step === "source") {
      // The source itself settles a pending join on leave. Keep the route locked until then.
      this.#release(state.target, failure);
    } else {
      this.#backToSelection(failure, "selection");
    }
  }

  leave(failure: string | null = null): void {
    const state = this.#state;
    switch (state.phase) {
      case "selection":
        return;
      case "joining":
      case "preparing":
        this.cancel(failure ?? undefined);
        return;
      case "active":
      case "resetting":
        this.#backToSelection(this.#release(state.target, failure), state.phase === "active" ? "attached" : "detached");
    }
  }

  #release(target: SessionTarget, failure: string | null): string | null {
    try {
      target.world.source.leave();
      return failure;
    } catch (error) {
      console.error(error);
      return failure ?? `Could not leave the world cleanly: ${errorMessage(error)}`;
    }
  }

  #backToSelection(failure: string | null, view: "selection" | "attached" | "detached"): void {
    this.#state = { phase: "selection", failure };
    if (view === "attached") { this.host.leaveView(); }
    if (view !== "selection") { this.host.showSelection(); }
    this.host.changed();
  }

  async restart(restart: (source: Resettable["source"]) => Promise<number> = (source) => source.reset()): Promise<void> {
    const target = this.active;
    if (target?.kind !== "practice" && target?.kind !== "scenario") { return; }
    const state = { phase: "resetting", target } as const;
    this.#state = state;
    try {
      this.host.leaveView();
      await restart(target.source);
      if (this.#state !== state) { return; }
      this.#state = { phase: "active", target };
      this.host.resumeView(target);
    } catch (error) {
      if (this.#state === state || this.active === target) {
        this.#backToSelection(this.#release(target, `Could not reset the world: ${errorMessage(error)}`),
          this.#state === state ? "detached" : "attached");
      }
    }
  }
}
