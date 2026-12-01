-- Account rosters (#1354, ADR 0017): the server-owned binding of an authenticated
-- OpenID Connect principal (issuer, subject) to the characters it owns. A character
-- belongs to at most one account and never moves; hosts check it before leasing.
CREATE TABLE mmorpg_characters.accounts (
  issuer text NOT NULL,
  subject text NOT NULL,
  -- The operator's standing: blocked refuses every credential; revoked_before
  -- (Unix seconds) refuses credentials issued at or before it.
  blocked boolean NOT NULL DEFAULT false,
  revoked_before bigint,
  PRIMARY KEY (issuer, subject)
);

CREATE TABLE mmorpg_characters.account_characters (
  character_id text PRIMARY KEY,
  issuer text NOT NULL,
  subject text NOT NULL,
  -- Class and sex chosen at creation (`ClassChoice::appearance`).
  appearance smallint NOT NULL,
  -- Creation order within the account.
  slot integer NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now(),
  FOREIGN KEY (issuer, subject) REFERENCES mmorpg_characters.accounts (issuer, subject),
  UNIQUE (issuer, subject, slot)
);

GRANT SELECT, INSERT, UPDATE ON mmorpg_characters.accounts TO mmorpg_characters_store;
GRANT SELECT, INSERT ON mmorpg_characters.account_characters TO mmorpg_characters_store;
