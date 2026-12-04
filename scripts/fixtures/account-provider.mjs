// Disposable smoke registration only. The runner copies this file beside its temporary npm install.
import { createServer } from "node:https";
import { readFileSync } from "node:fs";
import { generateKeyPairSync, randomBytes } from "node:crypto";
import { Provider } from "oidc-provider";

const [issuer, page] = process.argv.slice(2);
const { privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
const provider = new Provider(issuer, {
  clients: [{
    client_id: "disposable-game", application_type: "native", redirect_uris: ["http://127.0.0.1/", page + "/mmorpg/signin.html"],
    grant_types: ["authorization_code"], response_types: ["code"], token_endpoint_auth_method: "none",
  }],
  cookies: { keys: [randomBytes(32).toString("hex")] },
  jwks: { keys: [{ ...privateKey.export({ format: "jwk" }), kid: "smoke", alg: "RS256", use: "sig" }] },
  clientBasedCORS(_context, origin) { return origin === page; },
});
createServer({ key: readFileSync("leaf.key"), cert: readFileSync("leaf.pem") }, provider.callback())
  .listen(Number(new URL(issuer).port), "127.0.0.1");
