import { decodeControlReply, encodeControlRequest, type ControlReply } from "./control-wire";
import type { SessionConnection, SessionConnector, SessionEnd } from "./connection";
import { RECONNECT_TOKEN_BYTES, WELCOME_BYTES } from "./frames";
import type { SessionRoute } from "./route";

/**
 * The browser side of game-server's WebRTC session transport (game-server ADR 0015), the
 * same transport native Host World guests use (ADR 0011): a match hosted on someone's own
 * computer is reached through a `moenarch.com` setup-service lobby (#1418). The setup
 * service only carries rendezvous, signaling and short-lived TURN credentials; gameplay
 * runs on the negotiated peer connection, direct whenever ICE finds a path and through
 * TURN when it does not (Atlas 4.1.i145). The frames inside are the WebTransport session's:
 * channel 0 carries the datagrams, channel 1 the admission, welcome and control.
 */

/** The production setup service. A page URL can only redirect it to loopback, for local tests. */
export const SETUP_ORIGIN = "https://moenarch.com";
/** A setup-service lobby code: 12 Crockford base-32 characters. */
export const LOBBY_ID = /^[0123456789ABCDEFGHJKMNPQRSTVWXYZ]{12}$/;

const ADAPTER = "game-server-webrtc-v1";
/** `GSAD` + version 1: the host is ready for the admission ticket. */
const ADMISSION_READY = [71, 83, 65, 68, 1];
const TICKET_BYTES = 32;
const COMMAND_LANE_HEADER = [71, 83, 67, 76, 1, 3];
/** The whole negotiation and admission, like game-server's own client bound. */
const CONNECT_TIMEOUT_MS = 30_000;
const CONTROL_TIMEOUT_MS = 5_000;

type SignalEvent = { type?: unknown; from?: unknown; payload?: Record<string, unknown> };
type Seat = { participantId: string; hostParticipantId: string; token: string; socket: WebSocket };

function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function handled<T>(promise: Promise<T>): Promise<T> {
  promise.catch(() => undefined);
  return promise;
}

function withTimeout<T>(promise: Promise<T>, milliseconds: number, message: string): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return Promise.race([
    promise,
    new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new Error(message)), milliseconds); }),
  ]).finally(() => clearTimeout(timer));
}

/**
 * The lobby code of an invited match's route: `https://moenarch.com/lobbies/<code>/matches/br-…`
 * names a match hosted on someone's computer and reached through that setup-service lobby.
 */
export function lobbyOfRoute(route: SessionRoute): string | null {
  const lobbyId = /^\/lobbies\/([^/]+)$/.exec(route.prefix)?.[1];
  return route.origin === SETUP_ORIGIN && lobbyId && LOBBY_ID.test(lobbyId) ? lobbyId : null;
}

/**
 * The setup origin a page may use: production, or a loopback service when the page itself
 * is served from loopback (local acceptance). Anything else falls back to production.
 */
export function setupOrigin(requested: string | null, pageHostname: string): string {
  const loopback = (hostname: string) => hostname === "127.0.0.1" || hostname === "localhost" || hostname === "[::1]";
  if (!requested || !loopback(pageHostname)) { return SETUP_ORIGIN; }
  try {
    const url = new URL(requested);
    return url.protocol === "http:" && loopback(url.hostname) && url.pathname === "/" && !url.search
      ? url.origin
      : SETUP_ORIGIN;
  } catch {
    return SETUP_ORIGIN;
  }
}

/**
 * One guest seat in a setup-service lobby, joined on first use and kept for every
 * connection and resume to that lobby. The participant capability and TURN credentials
 * stay in this object's memory; they never enter a URL, log or storage.
 */
export class SetupLobbyGuest {
  readonly setupOrigin: string;
  readonly lobbyId: string;
  #seat: Promise<Seat> | null = null;
  readonly #listeners = new Set<(event: SignalEvent) => void>();

  constructor(setupOrigin: string, lobbyId: string) {
    if (!LOBBY_ID.test(lobbyId)) { throw new Error("The invitation's lobby code is not valid."); }
    this.setupOrigin = setupOrigin;
    this.lobbyId = lobbyId;
  }

  async #request(path: string, body: unknown, token?: string): Promise<Response> {
    return fetch(new URL(path, this.setupOrigin), {
      method: "POST",
      headers: { "Content-Type": "application/json", ...(token ? { Authorization: `Bearer ${token}` } : {}) },
      body: JSON.stringify(body),
      credentials: "omit",
      cache: "no-store",
      referrerPolicy: "no-referrer",
      signal: AbortSignal.timeout(10_000),
    });
  }

  async #join(): Promise<Seat> {
    const response = await this.#request(`/lobbies/${this.lobbyId}/join`, {});
    if (response.status === 404) { throw new Error("This match invitation has expired or its host has stopped. Ask the host for a new link."); }
    if (!response.ok) { throw new Error(`The match lobby refused to admit you (HTTP ${response.status}); it may be full.`); }
    const body = await response.json() as Record<string, unknown>;
    const { participantId, participantToken, hostParticipantId } = body;
    if (typeof participantId !== "string" || typeof participantToken !== "string" || typeof hostParticipantId !== "string") {
      throw new Error("The setup service answered the lobby join with invalid data.");
    }
    const url = new URL(`/lobbies/${this.lobbyId}/connect`, this.setupOrigin);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    url.searchParams.set("participantId", participantId);
    const socket = new WebSocket(url, ["multiplayer-setup-v1", `cap.${participantToken}`]);
    await withTimeout(new Promise<void>((resolve, reject) => {
      socket.addEventListener("open", () => resolve(), { once: true });
      socket.addEventListener("error", () => reject(new Error("The setup service's signaling connection failed.")), { once: true });
    }), 10_000, "The setup service's signaling connection timed out.");
    socket.addEventListener("message", (event) => {
      if (typeof event.data !== "string") { return; }
      let parsed: SignalEvent;
      try { parsed = JSON.parse(event.data) as SignalEvent; } catch { return; }
      for (const listener of this.#listeners) { listener(parsed); }
    });
    // A lost signaling connection ends this seat; the next connection joins again.
    socket.addEventListener("close", () => { this.#seat = null; });
    return { participantId, hostParticipantId, token: participantToken, socket };
  }

  /** The joined seat, joining the lobby the first time and after signaling was lost. */
  seat(): Promise<Seat> {
    if (!this.#seat) {
      const joining = this.#join();
      this.#seat = joining;
      joining.catch(() => { if (this.#seat === joining) { this.#seat = null; } });
    }
    return this.#seat;
  }

  /**
   * STUN and TURN servers for one connection. The STUN entries (the TURN hosts) give
   * server-reflexive candidates for a direct path; TURN is the relay fallback. Without
   * TURN on the service, only direct paths remain.
   */
  async iceServers(seat: Seat): Promise<RTCIceServer[]> {
    const response = await this.#request(`/lobbies/${this.lobbyId}/turn-credentials`, { participantId: seat.participantId }, seat.token);
    if (!response.ok) {
      console.warn("The setup service offers no relay; only a direct connection to the host can work.");
      return [];
    }
    const body = await response.json() as { iceServers?: RTCIceServer[] };
    const servers = Array.isArray(body.iceServers) ? body.iceServers : [];
    const stun = servers.flatMap((server) => Array.isArray(server.urls) ? server.urls : [server.urls])
      .filter((url) => url.startsWith("turn:") && !url.endsWith("transport=tcp"))
      .map((url) => `stun:${url.slice(5).split("?")[0]}`);
    return stun.length ? [...servers, { urls: [...new Set(stun)] }] : servers;
  }

  /** Receives every signaling event until the returned function is called. */
  listen(listener: (event: SignalEvent) => void): () => void {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }
}

const guests = new Map<string, SetupLobbyGuest>();

/** The page's one seat in a lobby, so rejoining or changing builds never takes a second seat. */
export function lobbyGuest(origin: string, lobbyId: string): SetupLobbyGuest {
  const key = `${origin} ${lobbyId}`;
  let guest = guests.get(key);
  if (!guest) { guest = new SetupLobbyGuest(origin, lobbyId); guests.set(key, guest); }
  return guest;
}

/** The match id and, for a resume, the reconnect token of a session route URL. */
export function parseConnectUrl(url: string): { matchId: string; reconnectToken: Uint8Array | null } {
  const path = new URL(url).pathname;
  const found = /\/matches\/([A-Za-z0-9_-]+)(?:\/reconnect\/([0-9a-f]+))?$/.exec(path);
  if (!found) { throw new Error("The match route is not a session route."); }
  const hex = found[2];
  if (hex === undefined) { return { matchId: found[1]!, reconnectToken: null }; }
  if (hex.length !== RECONNECT_TOKEN_BYTES * 2) { throw new Error("A reconnect token has 16 bytes."); }
  return { matchId: found[1]!, reconnectToken: Uint8Array.from(hex.match(/../g)!, (byte) => parseInt(byte, 16)) };
}

/** Queues a channel's messages so each can be awaited in order. */
function messageQueue(channel: RTCDataChannel) {
  const items: Uint8Array[] = [];
  const readers: ((bytes: Uint8Array) => void)[] = [];
  channel.addEventListener("message", (event: MessageEvent) => {
    if (!(event.data instanceof ArrayBuffer)) { return; }
    const bytes = new Uint8Array(event.data);
    const reader = readers.shift();
    if (reader) { reader(bytes); } else if (items.length < 64) { items.push(bytes); }
  });
  return (): Promise<Uint8Array> => {
    const next = items.shift();
    return next ? Promise.resolve(next) : new Promise((resolve) => readers.push(resolve));
  };
}

function opened(channel: RTCDataChannel): Promise<void> {
  return channel.readyState === "open"
    ? Promise.resolve()
    : new Promise((resolve) => channel.addEventListener("open", () => resolve(), { once: true }));
}

/** Reports whether the selected path is direct or relayed, the explicit fallback state. */
async function reportPath(pc: RTCPeerConnection): Promise<void> {
  const report = await pc.getStats();
  const values = [...report.values()] as Record<string, unknown>[];
  const transport = values.find((stat) => stat.type === "transport" && typeof stat.selectedCandidatePairId === "string");
  const pair = transport ? report.get(transport.selectedCandidatePairId as string) : values.find((stat) => stat.type === "candidate-pair" && stat.nominated && stat.state === "succeeded");
  if (!pair) { return; }
  const types = [report.get(pair.localCandidateId)?.candidateType, report.get(pair.remoteCandidateId)?.candidateType];
  const relayed = types.includes("relay");
  document.body.dataset.matchPath = relayed ? "relay" : "direct";
  console.info(`Match connection: ${relayed ? "relayed through TURN" : "direct"} (${types.join("/")}).`);
}

/**
 * A session connector that reaches the match through `guest`'s lobby. The URL it is
 * given names the match and, for a resume, the reconnect token, as for WebTransport.
 */
export function webRtcConnector(guest: SetupLobbyGuest): SessionConnector {
  return (url, receive): SessionConnection => {
    if (typeof RTCPeerConnection === "undefined") {
      throw new Error("This browser does not support WebRTC, which invited matches need.");
    }
    const { matchId, reconnectToken } = parseConnectUrl(url);
    let open = true;
    let pc: RTCPeerConnection | null = null;
    let realtime: RTCDataChannel | null = null;
    let session: RTCDataChannel | null = null;
    // Held for the connection's life: a browser may collect and close a channel nothing references.
    let commands: RTCDataChannel | null = null;
    let endSession: (end: SessionEnd) => void = () => undefined;
    const closed = new Promise<SessionEnd>((resolve) => { endSession = resolve; });
    const end = (end: SessionEnd) => {
      open = false;
      pc?.close();
      endSession(end);
    };
    // Control replies, in order; command rejections share the channel and are skipped.
    const replies: ((reply: ControlReply) => void)[] = [];
    let controlChain: Promise<unknown> = Promise.resolve();

    const connect = async (): Promise<Uint8Array> => {
      const seat = await guest.seat();
      const iceServers = await guest.iceServers(seat);
      if (!open) { throw new Error("The match connection was closed."); }
      pc = new RTCPeerConnection({ iceServers });
      const connection = pc;
      realtime = pc.createDataChannel("game-server.realtime.v1", { negotiated: true, id: 0, ordered: false, maxRetransmits: 0 });
      session = pc.createDataChannel("game-server.session.v1", { negotiated: true, id: 1 });
      commands = pc.createDataChannel("game-server.commands.v1", { negotiated: true, id: 2 });
      // Acknowledgements of the lane are not used: commands travel as datagrams.
      commands.addEventListener("message", () => undefined);
      for (const channel of [realtime, session, commands]) { channel.binaryType = "arraybuffer"; }
      realtime.addEventListener("message", (event: MessageEvent) => {
        if (event.data instanceof ArrayBuffer) { receive(new Uint8Array(event.data)); }
      });
      const nextSession = messageQueue(session);
      pc.addEventListener("connectionstatechange", () => {
        if (connection.connectionState === "failed" || connection.connectionState === "closed") {
          end({ kind: "lost", message: "The connection to the match host was lost." });
        }
      });
      session.addEventListener("close", () => end({ kind: "lost", message: "The match host closed the connection." }));

      await pc.setLocalDescription(await pc.createOffer());
      if (pc.iceGatheringState !== "complete") {
        // Offers carry their candidates; gathering is bounded so a slow relay cannot stall the join.
        await withTimeout(new Promise<void>((resolve) => {
          connection.addEventListener("icegatheringstatechange", () => { if (connection.iceGatheringState === "complete") { resolve(); } });
        }), 8_000, "gathering").catch(() => undefined);
      }
      const answered = new Promise<{ description: RTCSessionDescriptionInit; ticket: number[] }>((resolve) => {
        const stop = guest.listen((event) => {
          const payload = event.payload;
          if (event.type !== "signal" || event.from !== seat.hostParticipantId || !payload ||
            payload.adapter !== ADAPTER || payload.kind !== "answer" || payload.matchId !== matchId) { return; }
          const ticket = payload.ticket;
          if (!Array.isArray(ticket) || ticket.length !== TICKET_BYTES) { return; }
          stop();
          resolve({ description: payload.description as RTCSessionDescriptionInit, ticket: ticket as number[] });
        });
        void closed.then(stop);
      });
      seat.socket.send(JSON.stringify({
        type: "signal",
        to: seat.hostParticipantId,
        payload: { adapter: ADAPTER, kind: "offer", matchId, description: pc.localDescription },
      }));
      const { description, ticket } = await answered;
      await pc.setRemoteDescription(description);
      await Promise.all([realtime, session, commands].map(opened));
      const ready = await nextSession();
      if (ready.length !== ADMISSION_READY.length || ready.some((byte, index) => byte !== ADMISSION_READY[index])) {
        throw new Error("The match host sent an invalid admission marker.");
      }
      session.send(Uint8Array.from([...ticket, ...(reconnectToken ?? [])]));
      const welcome = await nextSession();
      if (welcome.length !== WELCOME_BYTES) { throw new Error("The match host sent an invalid welcome."); }
      // Opens the reliable command lane (`GSCL`, lane version 1, session protocol 3); the host
      // ends a peer whose lane never opens. Commands still travel as datagrams, as over WebTransport.
      commands.send(Uint8Array.from(COMMAND_LANE_HEADER));
      void (async () => {
        for (;;) {
          const frame = await nextSession();
          // `GSCT`: a control reply; anything else (a command rejection) is not awaited here.
          if (frame[0] === 71 && frame[1] === 83 && frame[2] === 67 && frame[3] === 84) {
            try { replies.shift()?.(decodeControlReply(frame)); } catch { /* invalid reply: the request times out */ }
          }
        }
      })();
      void reportPath(connection).catch(() => undefined);
      return welcome;
    };

    const welcome = handled(withTimeout(connect(), CONNECT_TIMEOUT_MS, "Connecting to the match host timed out.").catch((error: unknown) => {
      end({ kind: "lost", message: describe(error) });
      throw error;
    }));

    return {
      welcome,
      closed,
      send(datagram) {
        if (open && realtime?.readyState === "open") {
          try { realtime.send(datagram.slice()); } catch { /* unreliable by contract; `closed` reports a lost link */ }
        }
      },
      control(payload) {
        const exchange = controlChain.then(() => {
          const channel = session;
          if (!open || channel?.readyState !== "open") { throw new Error("The match connection is not open."); }
          const reply = new Promise<ControlReply>((resolve) => replies.push(resolve));
          channel.send(encodeControlRequest(payload).slice());
          // A late reply would answer the next request: a timeout ends the connection, as WebTransport's does.
          return withTimeout(reply, CONTROL_TIMEOUT_MS, "Control request timed out.").catch((error: unknown) => {
            end({ kind: "lost", message: describe(error) });
            throw error;
          });
        });
        controlChain = exchange.catch(() => undefined);
        return exchange;
      },
      close() {
        if (open) { end({ kind: "closed", code: 0, reason: "client left" }); }
      },
    };
  };
}
