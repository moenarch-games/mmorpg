import * as oauth from "oauth4webapi";
import type { ZoneServer } from "../world/online-config";
import { parseCertificateHash, type SessionRoute } from "./route";

/** A deployment's public registration. Query strings and host messages never configure it. */
export class AccountSignIn {
  #credential: { token: string; expires: number } | null = null;

  constructor(
    private readonly issuer: string,
    private readonly clientId: string,
    private readonly world: SessionRoute,
    private readonly redirect: URL,
  ) {}

  static forWorld(server: ZoneServer, env: ImportMetaEnv, pageOrigin: string): AccountSignIn | null {
    if (!env.VITE_OIDC_ISSUER || !env.VITE_OIDC_AUDIENCE || env.VITE_ZONE_SERVER !== server.route.url || server.lobby) return null;
    const pin = env.VITE_ZONE_CERT_HASH ? parseCertificateHash(env.VITE_ZONE_CERT_HASH) : null;
    if (pin?.join(",") !== server.certificateHash?.join(",")) return null;
    return new AccountSignIn(env.VITE_OIDC_ISSUER, env.VITE_OIDC_AUDIENCE, server.route,
      new URL(env.BASE_URL + "signin.html", pageOrigin));
  }

  forget(): void {
    this.#credential = null;
  }

  token(route: SessionRoute): string {
    if (route.origin !== this.world.origin || route.prefix !== this.world.prefix) {
      throw new Error("The destination is outside this account world's configured route.");
    }
    if (!this.#credential || this.#credential.expires <= Date.now() / 1000) {
      throw new Error("Account sign-in expired. Enter the world again to sign in.");
    }
    return this.#credential.token;
  }

  /** Called directly by Enter World while the browser still grants popup activation. */
  async prepare(entry: AbortSignal): Promise<void> {
    entry.throwIfAborted();
    if (this.#credential && this.#credential.expires > Date.now() / 1000 + 30) return;
    this.forget();
    if (this.redirect.protocol !== "https:" || new URL(this.issuer).protocol !== "https:") {
      throw new Error("Browser account sign-in requires HTTPS.");
    }
    const popup = window.open("about:blank", "_blank", "popup,width=560,height=680");
    if (!popup) throw new Error("Allow a sign-in popup for this game, then enter the world again.");
    popup.opener = null;
    const state = oauth.generateRandomState();
    const nonce = oauth.generateRandomNonce();
    const verifier = oauth.generateRandomCodeVerifier();
    const channel = new BroadcastChannel("mmorpg-signin-" + state);
    const signal = AbortSignal.any([entry, AbortSignal.timeout(180_000)]);
    try {
      const issuer = new URL(this.issuer);
      const provider = await oauth.processDiscoveryResponse(issuer, await oauth.discoveryRequest(issuer, { signal }));
      if (!provider.authorization_endpoint) throw new Error();
      const url = new URL(provider.authorization_endpoint);
      if (url.protocol !== "https:") throw new Error();
      const client = { client_id: this.clientId };
      const challenge = await oauth.calculatePKCECodeChallenge(verifier);
      signal.throwIfAborted();
      const params = {
        response_type: "code", client_id: this.clientId, scope: "openid", redirect_uri: this.redirect.href,
        state, nonce, code_challenge: challenge, code_challenge_method: "S256",
      };
      for (const [key, value] of Object.entries(params)) url.searchParams.set(key, value);
      const callback = await new Promise<URLSearchParams>((resolve, reject) => {
        signal.addEventListener("abort", () => reject(signal.reason), { once: true });
        channel.onmessage = ({ data }: MessageEvent<unknown>) => {
          if (typeof data === "string") resolve(new URLSearchParams(data));
        };
        popup.location.replace(url.href);
      });
      const validated = oauth.validateAuthResponse(provider, client, callback, state);
      const response = await oauth.authorizationCodeGrantRequest(provider, client, oauth.None(), validated,
        this.redirect.href, verifier, { signal });
      const tokens = await oauth.processAuthorizationCodeResponse(provider, client, response,
        { expectedNonce: nonce, requireIdToken: true });
      await oauth.validateApplicationLevelSignature(provider, response, { signal });
      signal.throwIfAborted();
      const claims = oauth.getValidatedIdTokenClaims(tokens);
      if (!tokens.id_token || !claims) throw new Error();
      this.#credential = { token: tokens.id_token, expires: claims.exp };
    } catch {
      entry.throwIfAborted();
      throw new Error("Account sign-in did not finish. Check the provider window and try again.");
    } finally {
      channel.close();
      popup.close();
    }
  }
}
