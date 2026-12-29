/** Build-time configuration Vite inlines from `VITE_*` environment variables. */
interface ImportMetaEnv {
  /** The deployed base path (`/mmorpg/`), where `web/public` files are served. */
  readonly BASE_URL: string;
  /** True in `vite build` output, false on the dev server. */
  readonly PROD: boolean;
  /** True on the dev server: development-only views such as the body overlay (#39). */
  readonly DEV: boolean;
  /** A development zone host's admission route; "Play online" offers it (see scripts/dev-browser-online.sh). */
  readonly VITE_ZONE_SERVER?: string;
  readonly VITE_OIDC_ISSUER?: string;
  readonly VITE_OIDC_AUDIENCE?: string;
  /** The base64 SHA-256 hash of that host's self-signed development certificate. */
  readonly VITE_ZONE_CERT_HASH?: string;
  /** The size of the built `mmorpg-wasm` module (vite.config.ts), for its download progress; absent in unit tests. */
  readonly WASM_BYTES?: number;
}

interface ImportMeta {
  readonly env: ImportMetaEnv;
  /** The dev server's hot-module context; absent in `vite build` output (the tuning loop, #1591). */
  readonly hot?: import("vite/types/hot.d.ts").ViteHotContext;
}
