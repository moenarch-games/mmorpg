import type { RendererEnvironment } from "@moritzbrantner/three-d-renderer";
import type { Color } from "./scenery";

/** Palette and renderer environment for the cosmetic twenty-minute day. */
export type EnvironmentStyle = {
  palette: typeof PALETTE;
  /** Terrain colours by `mmorpg-scenery` biome name; unknown biomes keep their exported base colour. */
  biomeColors: Readonly<Record<string, Color>>;
  sky: SkyStops;
  water: { color: Color };
  /** Camera-distance fog and directional light defaults at noon. */
  fog: { color: Color; nearMetres: number; farMetres: number };
  sun: { color: Color };
};

export type SkyStops = { zenith: Color; upper: Color; horizon: Color; ground: Color };

const PALETTE = {
  roofRed: "#a3472f",
  stone: "#aaa396",
  woodDark: "#5f4430",
  barnRed: "#9b3b2c",
  oakLeaves: "#4e7d32",
  pineNeedles: "#2e5a36",
  birchLeaves: "#8fb54e",
  rockDark: "#77726a",
} as const;

export const ENVIRONMENT: EnvironmentStyle = {
  palette: PALETTE,
  biomeColors: {
    meadow: "#667d46",
    hub: "#71834e",
    woods: "#4d653b",
    hollow: "#667348",
    farmland: "#7a5836",
    road: "#a4865c",
    plaza: "#8e7e61",
    shore: "#cdbb88",
    "lake bed": "#5e5a44",
    foothills: "#61774b",
    highland: "#6f7d52",
    rock: "#8b877e",
    snow: "#eef1f5",
  },
  sky: { zenith: "#3f78c4", upper: "#78a9dd", horizon: "#cfe0ea", ground: "#b8c9c8" },
  water: { color: "#3f86a0" },
  fog: { color: "#9faeb3", nearMetres: 140, farMetres: 620 },
  sun: { color: "#fff4df" },
};

export function channels(color: Color): [number, number, number] {
  const value = Number.parseInt(color.slice(1), 16);
  return [(value >> 16) & 0xff, (value >> 8) & 0xff, value & 0xff];
}

function toHex([red, green, blue]: readonly number[]): Color {
  const byte = (channel: number | undefined) => Math.round(Math.min(255, Math.max(0, channel ?? 0))).toString(16).padStart(2, "0");
  return `#${byte(red)}${byte(green)}${byte(blue)}`;
}

/** Linear blend of two `#rrggbb` colours in sRGB, `t` clamped to [0, 1]. */
export function mixColor(from: Color, to: Color, t: number): Color {
  const amount = Math.min(1, Math.max(0, Number.isFinite(t) ? t : 0));
  const a = channels(from);
  const b = channels(to);
  return toHex(a.map((channel, index) => channel + (b[index]! - channel) * amount));
}

/** Scales a colour's channels, e.g. 0.85 to darken; the result stays a valid colour. */
export function shadeColor(color: Color, factor: number): Color {
  return toHex(channels(color).map((channel) => channel * factor));
}

/** A periodic presentation clock; zero is noon, half a cycle is midnight. */
function cycle(dayFraction: number): { daylight: number; dusk: number; angle: number } {
  const fraction = Number.isFinite(dayFraction) ? dayFraction - Math.floor(dayFraction) : 0;
  const angle = fraction * 2 * Math.PI;
  const elevation = Math.cos(angle);
  const amount = Math.min(1, Math.max(0, (elevation + 0.15) / 0.8));
  const daylight = amount * amount * (3 - 2 * amount);
  return { daylight, dusk: (1 - elevation * elevation) ** 3, angle };
}

/** Sky, distance fog and lights share the same smooth cosmetic cycle. */
export function skyAt(style: EnvironmentStyle, dayFraction: number): SkyStops {
  const { daylight, dusk } = cycle(dayFraction);
  const blend = (day: Color, night: Color, twilight: Color) => mixColor(mixColor(night, day, daylight), twilight, dusk * 0.55);
  return {
    zenith: blend(style.sky.zenith, "#10223f", "#554f78"),
    upper: blend(style.sky.upper, "#1a3553", "#986f89"),
    horizon: blend(style.sky.horizon, "#38475e", "#e4a176"),
    ground: blend(style.sky.ground, "#26394a", "#8e7774"),
  };
}

export function environmentAt(style: EnvironmentStyle, dayFraction: number): RendererEnvironment {
  const { daylight, dusk, angle } = cycle(dayFraction);
  const sky = skyAt(style, dayFraction);
  return {
    background: sky.horizon,
    sky: {
      skyColor: mixColor("#8fa4c9", style.sky.upper, daylight),
      groundColor: mixColor("#56657b", style.sky.ground, daylight),
      intensity: 0.9 + daylight * 0.8,
    },
    sun: {
      direction: [Math.sin(angle) * 18 + 10 * Math.cos(angle), 6 + 12 * Math.cos(angle) ** 2, 8],
      color: mixColor(mixColor("#9cb8eb", style.sun.color, daylight), "#ffc08a", dusk * 0.7),
      intensity: 0.35 + daylight * 1.85,
    },
    fog: { color: mixColor(sky.horizon, style.fog.color, daylight), near: style.fog.nearMetres, far: style.fog.farMetres },
  };
}
