import { expect, test } from "bun:test";
import { AccountSignIn } from "../src/session/account-signin";
import { parseCertificateHash, parseSessionRoute } from "../src/session/route";

test("account sign-in requires the exact deployed route and certificate trust", () => {
  const route = parseSessionRoute("https://world.example/game/matches/zone-1");
  const server = { route, label: "world", certificateHash: null };
  const page = "https://game.example";
  const registration = { BASE_URL: "/mmorpg/", DEV: false, PROD: true, VITE_ZONE_SERVER: route.url,
    VITE_OIDC_ISSUER: "https://accounts.example", VITE_OIDC_AUDIENCE: "game" };
  const pin = btoa("x".repeat(32));
  const pinned = { ...server, certificateHash: parseCertificateHash(pin) };
  expect(AccountSignIn.forWorld(server, registration, page)).not.toBeNull();
  expect(AccountSignIn.forWorld(pinned, registration, page)).toBeNull();
  expect(AccountSignIn.forWorld(pinned, { ...registration, VITE_ZONE_CERT_HASH: pin }, page)).not.toBeNull();
  expect(AccountSignIn.forWorld(pinned, { ...registration, VITE_ZONE_CERT_HASH: btoa("z".repeat(32)) }, page)).toBeNull();
  expect(AccountSignIn.forWorld(server, { ...registration, VITE_ZONE_CERT_HASH: pin }, page)).toBeNull();
  const other = parseSessionRoute("https://other.example/game/matches/zone-1");
  expect(AccountSignIn.forWorld({ ...server, route: other }, registration, page)).toBeNull();
  expect(() => AccountSignIn.forWorld(server, registration, page)!.token(other)).toThrow("outside");
});
