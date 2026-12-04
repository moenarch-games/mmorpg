import type { WorldCommand } from "../../command-wire";
import type { SessionConnector } from "../../session/connection";
import type { SessionRoute } from "../../session/route";
import { OnlineZoneSource } from "../online-zone-source";
import type { PredictionHandle } from "../own-body-prediction";
import { DEFAULT_JOIN_CHARACTER, type JoinCharacter, type WorldSource } from "../world-source";
import {
  canSendCharacterCommand, decodeMatchProjection, encodeBuild,
  encodeCharacterCommand, type ArenaEquipment, type MatchProjection,
} from "./protocol";

/**
 * The fortress content revisions (#552) a host may project: a match without hit rewind, and one
 * running the arena netcode trial's capped hit rewind (#680), the host's per-match option.
 */
export type ArenaContentRevisions = { baseline: bigint; hitRewind: bigint };

/** A mode envelope over the existing session source, without another transport or animation loop. */
export class BattleRoyaleSource implements WorldSource {
  readonly #session: OnlineZoneSource;
  readonly #revisions: ArenaContentRevisions;
  readonly predicted: boolean;
  #match: MatchProjection | null = null;

  constructor(options: {
    route: SessionRoute;
    connector: SessionConnector;
    contentRevisions: ArenaContentRevisions;
    equipment(character: JoinCharacter): ArenaEquipment;
    /** Production prediction. Explicit baseline diagnostics omit the factory. */
    createPrediction?: () => PredictionHandle;
  }) {
    const expectedMatch = BigInt(`0x${options.route.matchId.slice(3)}`);
    const revisions = options.contentRevisions;
    this.#revisions = revisions;
    this.predicted = options.createPrediction !== undefined;
    this.#session = new OnlineZoneSource({
      route: options.route,
      contentRevision: revisions.baseline,
      connector: options.connector,
      ...(options.createPrediction ? { createPrediction: options.createPrediction } : {}),
      activityProtocol: {
        wrapCommand: encodeCharacterCommand,
        initialCommand: (character) => encodeBuild(character, options.equipment(character)),
        decodeProjection: (payload, sheets) => {
          const match = decodeMatchProjection(payload, [revisions.baseline, revisions.hitRewind], sheets);
          if (match.matchId !== expectedMatch) {
            throw new Error("The host sent another Battle Royale match.");
          }
          const zone = match.zone;
          // Delivery acknowledges mode setup as well as character commands. Session time continues
          // after gameplay freezes; keep the original projection's wire bytes for the Rust presenter.
          zone.tick = match.tick;
          zone.acknowledgedSequence = match.acknowledgedSequence;
          if (!this.#match || match.tick > this.#match.tick) { this.#match = match; }
          return { snapshot: zone, finished: match.phase === "finished" };
        },
      },
    });
  }

  get match(): MatchProjection | null { return this.#match; }

  /** Whether the joined match rewinds hits (#680), told by its content revision; null before a projection. */
  get hitRewind(): boolean | null {
    const match = this.#match;
    return match ? match.zone.contentRevision === this.#revisions.hitRewind : null;
  }

  join(character: JoinCharacter = DEFAULT_JOIN_CHARACTER): Promise<number> {
    this.#match = null;
    return this.#session.join(character);
  }

  leave(): void {
    this.#session.leave();
  }

  sendCommand(command: WorldCommand): number | null {
    const match = this.#match;
    const viewerId = this.#session.latestProjection()?.viewerId;
    if (!match || !match.players.some((player) => player.id === viewerId && player.alive) ||
      !canSendCharacterCommand(command, match.phase)) {
      return null;
    }
    return this.#session.sendCommand(command);
  }

  advance(deltaSeconds: number) { return this.#session.advance(deltaSeconds); }

  latestProjection() { return this.#session.latestProjection(); }

  shown() { return this.#session.shown(); }

  linkState() { return this.#session.linkState(); }
}
