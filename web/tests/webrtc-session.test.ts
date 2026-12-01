import { describe, expect, test } from "bun:test";
import { parseSessionRoute, reconnectUrl } from "../src/session/route";
import { SETUP_ORIGIN, lobbyOfRoute, parseConnectUrl, setupOrigin } from "../src/session/webrtc";

describe("invited arena matches over WebRTC (#1418)", () => {
  const invited = "https://moenarch.com/lobbies/0123456789AB/matches/br-0000000000000001";

  test("a moenarch.com lobby route names its lobby; other routes do not", () => {
    expect(lobbyOfRoute(parseSessionRoute(invited, "battle-royale"))).toBe("0123456789AB");
    expect(lobbyOfRoute(parseSessionRoute("https://moenarch.com/lobbies/0123456789ab/matches/br-0000000000000001", "battle-royale"))).toBeNull();
    expect(lobbyOfRoute(parseSessionRoute("https://evil.example/lobbies/0123456789AB/matches/br-0000000000000001", "battle-royale"))).toBeNull();
    expect(lobbyOfRoute(parseSessionRoute("https://127.0.0.1:4433/game/matches/br-0000000000000001", "battle-royale"))).toBeNull();
  });

  test("the connector reads the match and a resume's token from the session URL", () => {
    const route = parseSessionRoute(invited, "battle-royale");
    expect(parseConnectUrl(route.url)).toEqual({ matchId: "br-0000000000000001", reconnectToken: null });
    const token = Uint8Array.from({ length: 16 }, (_, index) => index * 17);
    expect(parseConnectUrl(reconnectUrl(route, token))).toEqual({ matchId: "br-0000000000000001", reconnectToken: token });
  });

  test("only a loopback page may use a loopback setup service", () => {
    expect(setupOrigin(null, "moenarch-games.github.io")).toBe(SETUP_ORIGIN);
    expect(setupOrigin("http://127.0.0.1:8787", "moenarch-games.github.io")).toBe(SETUP_ORIGIN);
    expect(setupOrigin("http://127.0.0.1:8787", "127.0.0.1")).toBe("http://127.0.0.1:8787");
    expect(setupOrigin("https://evil.example", "127.0.0.1")).toBe(SETUP_ORIGIN);
  });
});
