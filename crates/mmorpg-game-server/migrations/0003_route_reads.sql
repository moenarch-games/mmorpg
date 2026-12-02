-- The route service's read-only login (#1356, ADR 0018). The directory migration created
-- mmorpg_zone_routes with read access to the routing facts; the global backend composes it
-- with read access to the committed character records and the account rosters it checks
-- entitlement against. It grants no coordination, character or journal mutation.
GRANT USAGE ON SCHEMA mmorpg_characters TO mmorpg_zone_routes;
GRANT SELECT ON mmorpg_characters.migrations, mmorpg_characters.entries,
  mmorpg_characters.accounts, mmorpg_characters.account_characters TO mmorpg_zone_routes;
