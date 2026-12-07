/**
 * The shared interface theme (`content/ui/theme.json`, read natively by
 * `mmorpg_client_model::theme`) as CSS custom properties: `--ui-color-gold`,
 * `--ui-radius-panel`, `--ui-space-md`, `--ui-text-body`, `--ui-motion-fast`,
 * and the in-game HUD palette as `--ui-game-<section>-<name>`, e.g.
 * `--ui-game-combat-text-critical` or `--ui-game-chat-yell` (#1590).
 * Vite writes the result into the page's head when it builds.
 */
type Group = Record<string, unknown>;
type ThemeFile = { schema_version: number } & Record<string, Group | number>;

const UNITS: Record<string, string> = { radius: "px", space: "px", text: "px", motion_ms: "ms", nameplate: "px" };
const COLOR = /^#([0-9a-f]{6}|[0-9a-f]{8})$/i;
const css = (name: string) => name.replaceAll("_", "-");

function colorLine(path: string, variable: string, value: unknown): string {
  if (typeof value !== "string" || !COLOR.test(value)) { throw new Error(`${path} is not #rrggbb or #rrggbbaa`); }
  return `  --ui-${variable}: ${value};`;
}

export function themeCss(json: string): string {
  const theme = JSON.parse(json) as ThemeFile;
  if (theme.schema_version !== 1) { throw new Error(`theme schema ${theme.schema_version} is not 1`); }
  const lines: string[] = [];
  for (const [group, values] of Object.entries(theme)) {
    if (group === "schema_version" || typeof values !== "object") { continue; }
    const prefix = group === "motion_ms" ? "motion" : group;
    for (const [name, value] of Object.entries(values)) {
      if (group === "color") {
        lines.push(colorLine(`color.${name}`, `color-${css(name)}`, value));
      } else if (group === "game") {
        if (typeof value !== "object" || value === null) { throw new Error(`game.${name} is not a colour section`); }
        for (const [entry, color] of Object.entries(value)) {
          lines.push(colorLine(`game.${name}.${entry}`, `game-${css(name)}-${css(entry)}`, color));
        }
      } else {
        const unit = UNITS[group];
        if (!unit || typeof value !== "number") { throw new Error(`${group}.${name} is not a known number`); }
        lines.push(`  --ui-${prefix}-${css(name)}: ${value}${unit};`);
      }
    }
  }
  return `/* Generated from content/ui/theme.json by web/scripts/ui-theme.ts. */\n:root {\n${lines.join("\n")}\n}\n`;
}
