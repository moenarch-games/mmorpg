//! The balance sheet's aggregation, target bands, outliers and outputs (#1765).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use mmorpg_core::{PlayerClass, TICK_HZ};
use strum::VariantArray;

use super::{Fight, Gear, Outcome, Tier};

/// One cell of the matrix. The field order is the sheet's row order.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Cell {
    pub level: u8,
    pub template: u32,
    pub pull: u8,
    pub class: PlayerClass,
    pub gear: Gear,
    pub name: String,
    pub family: String,
    pub tier: Tier,
    pub creature_health: u32,
}

impl Cell {
    fn band(&self) -> &'static str {
        match self.level {
            1 | 2 => "1-2",
            3 | 4 => "3-4",
            _ => "5-6",
        }
    }

    fn label(&self) -> String {
        format!(
            "{} L{} vs {} L{}{}",
            self.class.name(),
            self.level,
            self.name,
            self.level,
            if self.pull > 1 {
                format!(" ×{}", self.pull)
            } else {
                String::new()
            }
        )
    }
}

/// A cell's measurements over every seed.
#[derive(Clone, Debug, PartialEq)]
pub struct CellResult {
    pub cell: Cell,
    pub fights: u32,
    pub wins: u32,
    pub deaths: u32,
    pub timeouts: u32,
    /// Mean seconds to kill over the wins.
    pub ttk_s: Option<f64>,
    /// Mean damage taken over every fight, in percent of maximum health.
    pub damage_taken_pct: f64,
    /// Mean health left over the wins, in percent of maximum health.
    pub health_left_pct: Option<f64>,
    pub resource: &'static str,
    pub resource_spent: f64,
    pub resource_gained: f64,
    pub resource_end: f64,
    pub resource_max: u16,
    /// Mean seconds resting after a win.
    pub rest_s: Option<f64>,
    pub rest_capped: u32,
    /// Rest over fight plus rest, over the wins, in percent.
    pub downtime_share: Option<f64>,
    pub health_regen_per_s: Option<f64>,
    pub mana_regen_per_s: Option<f64>,
    pub abilities_per_fight: f64,
    pub swings_per_fight: f64,
}

const HZ: f64 = TICK_HZ as f64;

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0_u32), |(sum, count), value| (sum + value, count + 1));
    (count > 0).then(|| sum / f64::from(count))
}

fn round(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

impl CellResult {
    #[must_use]
    pub fn new(cell: Cell, fights: &[Fight]) -> Self {
        let wins: Vec<&Fight> = fights
            .iter()
            .filter(|fight| fight.outcome == Outcome::Win)
            .collect();
        let count = |outcome| {
            fights
                .iter()
                .filter(|fight| fight.outcome == outcome)
                .count() as u32
        };
        let percent = |part: u32, whole: u32| f64::from(part) * 100.0 / f64::from(whole.max(1));
        let rest_ticks: u64 = wins.iter().map(|fight| fight.rest_ticks).sum();
        let fight_ticks: u64 = wins.iter().map(|fight| fight.fight_ticks).sum();
        let rest_s = rest_ticks as f64 / HZ;
        let resource = match cell.class.resource() {
            mmorpg_core::ResourceKind::Rage => "rage",
            mmorpg_core::ResourceKind::Focus => "focus",
            mmorpg_core::ResourceKind::Mana => "mana",
            mmorpg_core::ResourceKind::Faith => "faith",
        };
        let all = |get: &dyn Fn(&Fight) -> f64| round(mean(fights.iter().map(get)).unwrap_or(0.0));
        Self {
            fights: fights.len() as u32,
            wins: wins.len() as u32,
            deaths: count(Outcome::Death),
            timeouts: count(Outcome::Timeout),
            ttk_s: mean(wins.iter().map(|fight| fight.fight_ticks as f64 / HZ)).map(round),
            damage_taken_pct: all(&|fight| percent(fight.damage_taken, fight.max_health)),
            health_left_pct: mean(
                wins.iter()
                    .map(|fight| percent(fight.health_left, fight.max_health)),
            )
            .map(round),
            resource,
            resource_spent: all(&|fight| f64::from(fight.resource_spent)),
            resource_gained: all(&|fight| f64::from(fight.resource_gained)),
            resource_end: all(&|fight| f64::from(fight.resource_end)),
            resource_max: fights.first().map_or(0, |fight| fight.resource_max),
            rest_s: mean(wins.iter().map(|fight| fight.rest_ticks as f64 / HZ)).map(round),
            rest_capped: wins.iter().filter(|fight| fight.rest_capped).count() as u32,
            downtime_share: (!wins.is_empty()).then(|| {
                round(rest_ticks as f64 * 100.0 / (rest_ticks + fight_ticks).max(1) as f64)
            }),
            health_regen_per_s: (rest_s > 0.0).then(|| {
                round(
                    wins.iter()
                        .map(|fight| f64::from(fight.rest_health_gained))
                        .sum::<f64>()
                        / rest_s,
                )
            }),
            mana_regen_per_s: (rest_s > 0.0 && resource == "mana").then(|| {
                round(
                    wins.iter()
                        .map(|fight| f64::from(fight.rest_mana_gained))
                        .sum::<f64>()
                        / rest_s,
                )
            }),
            abilities_per_fight: all(&|fight| f64::from(fight.abilities_used)),
            swings_per_fight: all(&|fight| f64::from(fight.swings)),
            cell,
        }
    }

    fn death_rate(&self) -> f64 {
        f64::from(self.deaths) * 100.0 / f64::from(self.fights.max(1))
    }
}

/// A proposed target band for one kind of fight.
#[derive(Clone, Copy, Debug)]
pub struct Band {
    pub tier: Tier,
    pub pull: u8,
    pub ttk_s: [f64; 2],
    pub max_death_pct: f64,
    pub damage_pct: [f64; 2],
    pub max_downtime_pct: f64,
}

/// The proposed bands (#1765): an on-level ordinary creature dies in 8–20 s and costs 15–60%
/// of health; a pull of two is a real fight, of three a dangerous one; a heavy creature is a
/// long single fight; an elite is a hard solo fight that a solo player sometimes loses.
pub const BANDS: [Band; 5] = [
    Band {
        tier: Tier::Normal,
        pull: 1,
        ttk_s: [8.0, 20.0],
        max_death_pct: 0.0,
        damage_pct: [15.0, 60.0],
        max_downtime_pct: 50.0,
    },
    Band {
        tier: Tier::Normal,
        pull: 2,
        ttk_s: [16.0, 40.0],
        max_death_pct: 25.0,
        damage_pct: [35.0, 90.0],
        max_downtime_pct: 55.0,
    },
    Band {
        tier: Tier::Normal,
        pull: 3,
        ttk_s: [24.0, 60.0],
        max_death_pct: 75.0,
        damage_pct: [50.0, 100.0],
        max_downtime_pct: 60.0,
    },
    Band {
        tier: Tier::Heavy,
        pull: 1,
        ttk_s: [20.0, 45.0],
        max_death_pct: 25.0,
        damage_pct: [40.0, 95.0],
        max_downtime_pct: 55.0,
    },
    Band {
        tier: Tier::Elite,
        pull: 1,
        ttk_s: [30.0, 90.0],
        max_death_pct: 50.0,
        damage_pct: [60.0, 100.0],
        max_downtime_pct: 60.0,
    },
];

/// A class whose time-to-kill against one cell differs from the classes' median by more than
/// these factors is an outlier.
pub const CLASS_SPREAD: [f64; 2] = [0.6, 1.6];

fn band(cell: &Cell) -> Option<&'static Band> {
    BANDS
        .iter()
        .find(|band| band.tier == cell.tier && band.pull == cell.pull)
}

#[derive(Clone, Debug)]
pub struct Outlier {
    pub label: String,
    pub metric: &'static str,
    pub value: f64,
    pub target: String,
    /// How far outside the band, as a ratio (1 is on its edge).
    pub severity: f64,
}

/// The sheet's summary.
pub struct Summary {
    pub seeds: u32,
    pub outliers: Vec<Outlier>,
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    Some(if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    })
}

fn severity(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

impl Summary {
    #[must_use]
    pub fn new(results: &[CellResult], seeds: u32) -> Self {
        let mut outliers = Vec::new();
        for result in results {
            let cell = &result.cell;
            let Some(band) = band(cell) else { continue };
            let mut flag = |metric, value: f64, target: String, how_far: f64| {
                outliers.push(Outlier {
                    label: cell.label(),
                    metric,
                    value: round(value),
                    target,
                    severity: severity(how_far),
                });
            };
            if result.timeouts > 0 {
                flag(
                    "timeouts",
                    f64::from(result.timeouts),
                    "0".into(),
                    10.0 + f64::from(result.timeouts),
                );
            }
            if result.death_rate() > band.max_death_pct {
                flag(
                    "death %",
                    result.death_rate(),
                    format!("≤ {}", band.max_death_pct),
                    1.0 + (result.death_rate() - band.max_death_pct) / 25.0,
                );
            }
            if let Some(ttk) = result.ttk_s {
                let [low, high] = band.ttk_s;
                if ttk < low {
                    flag("TTK s", ttk, format!("{low}–{high}"), low / ttk.max(0.1));
                } else if ttk > high {
                    flag("TTK s", ttk, format!("{low}–{high}"), ttk / high);
                }
            }
            {
                let low = band.damage_pct[0];
                let taken = result.damage_taken_pct;
                if result.deaths == 0 && taken < low {
                    flag(
                        "damage taken %",
                        taken,
                        format!("{}–{}", band.damage_pct[0], band.damage_pct[1]),
                        1.0 + (low - taken) / low,
                    );
                }
            }
            if let Some(share) = result.downtime_share
                && share > band.max_downtime_pct
            {
                flag(
                    "downtime %",
                    share,
                    format!("≤ {}", band.max_downtime_pct),
                    share / band.max_downtime_pct,
                );
            }
        }
        // Class spread: each class against the classes' median for the same fight.
        let mut fights: BTreeMap<(u8, u32, u8), Vec<&CellResult>> = BTreeMap::new();
        for result in results {
            let cell = &result.cell;
            fights
                .entry((cell.level, cell.template, cell.pull))
                .or_default()
                .push(result);
        }
        for group in fights.values() {
            let Some(middle) = median(group.iter().filter_map(|result| result.ttk_s).collect())
            else {
                continue;
            };
            for result in group {
                let Some(ttk) = result.ttk_s else { continue };
                let ratio = ttk / middle;
                if ratio < CLASS_SPREAD[0] || ratio > CLASS_SPREAD[1] {
                    outliers.push(Outlier {
                        label: result.cell.label(),
                        metric: "TTK vs class median",
                        value: severity(ratio),
                        target: format!(
                            "{}–{}× of {middle:.1} s",
                            CLASS_SPREAD[0], CLASS_SPREAD[1]
                        ),
                        severity: severity(ratio.max(1.0 / ratio) / CLASS_SPREAD[1]),
                    });
                }
            }
        }
        outliers.sort_by(|a, b| {
            b.severity
                .total_cmp(&a.severity)
                .then_with(|| a.label.cmp(&b.label))
                .then_with(|| a.metric.cmp(b.metric))
        });
        Self { seeds, outliers }
    }

    /// Median TTK, death rate and cell count per class for the cells `select` keeps.
    fn per_class(
        results: &[CellResult],
        select: &dyn Fn(&Cell) -> bool,
    ) -> BTreeMap<PlayerClass, (Option<f64>, f64, usize)> {
        PlayerClass::VARIANTS
            .iter()
            .map(|&class| {
                let cells: Vec<&CellResult> = results
                    .iter()
                    .filter(|result| result.cell.class == class && select(&result.cell))
                    .collect();
                let ttk = median(cells.iter().filter_map(|result| result.ttk_s).collect());
                let (deaths, fights) = cells.iter().fold((0, 0), |(d, f), result| {
                    (d + result.deaths, f + result.fights)
                });
                (
                    class,
                    (
                        ttk.map(round),
                        round(f64::from(deaths) * 100.0 / f64::from(fights.max(1))),
                        cells.len(),
                    ),
                )
            })
            .collect()
    }

    #[must_use]
    pub fn markdown(&self, results: &[CellResult]) -> String {
        let mut out = String::new();
        let fights: u32 = results.iter().map(|result| result.fights).sum();
        let _ = writeln!(
            out,
            "# Balance sheet\n\nGenerated by `cargo run --release -p mmorpg-scenarios --locked -- balance --out docs/reviews/balance` (#1765): {} cells, {} fights ({} seeds each), content revision `{:016x}`. Every class fights every Greyhaven creature template at each of its levels on flat ground, at the same level, alone and (aggressive ordinary templates) in pulls of two and three; a bot plays the class's rotation and then rests to 95% health and mana. Times are game seconds. See [README.md](README.md) for the method, the target bands and the narrative.\n",
            results.len(),
            fights,
            self.seeds,
            mmorpg_greyhaven::greyhaven_vale::content().revision(),
        );
        let _ = writeln!(out, "## Target bands (proposed)\n");
        let _ = writeln!(
            out,
            "| Fight | TTK s | Deaths | Damage taken % of max health | Downtime share |\n| --- | --- | --- | --- | --- |"
        );
        for band in BANDS {
            let _ = writeln!(
                out,
                "| {} ×{} | {}–{} | ≤ {}% | {}–{} | ≤ {}% |",
                band.tier.name(),
                band.pull,
                band.ttk_s[0],
                band.ttk_s[1],
                band.max_death_pct,
                band.damage_pct[0],
                band.damage_pct[1],
                band.max_downtime_pct
            );
        }
        let _ = writeln!(
            out,
            "\nA class whose TTK in one fight is below {}× or above {}× the classes' median is flagged too.\n",
            CLASS_SPREAD[0], CLASS_SPREAD[1]
        );
        type Select = Box<dyn Fn(&Cell) -> bool>;
        let columns: Vec<(&str, Select)> = vec![
            (
                "normal ×1",
                Box::new(|cell: &Cell| cell.tier == Tier::Normal && cell.pull == 1),
            ),
            (
                "normal ×2",
                Box::new(|cell: &Cell| cell.tier == Tier::Normal && cell.pull == 2),
            ),
            (
                "normal ×3",
                Box::new(|cell: &Cell| cell.tier == Tier::Normal && cell.pull == 3),
            ),
            ("heavy ×1", Box::new(|cell: &Cell| cell.tier == Tier::Heavy)),
            ("elite ×1", Box::new(|cell: &Cell| cell.tier == Tier::Elite)),
        ];
        let _ = writeln!(
            out,
            "## Time-to-kill per class and tier\n\nMedian TTK in seconds over the won cells / death rate over every fight.\n"
        );
        let header: Vec<&str> = columns.iter().map(|(name, _)| *name).collect();
        let _ = writeln!(
            out,
            "| Class | {} |\n| --- |{}",
            header.join(" | "),
            " --- |".repeat(header.len())
        );
        let tables: Vec<_> = columns
            .iter()
            .map(|(_, select)| Self::per_class(results, select.as_ref()))
            .collect();
        for &class in PlayerClass::VARIANTS {
            let row: Vec<String> = tables
                .iter()
                .map(|table| {
                    let (ttk, deaths, cells) = table[&class];
                    if cells == 0 {
                        "—".into()
                    } else {
                        format!(
                            "{} / {deaths}%",
                            ttk.map_or("—".into(), |ttk| format!("{ttk}"))
                        )
                    }
                })
                .collect();
            let _ = writeln!(out, "| {} | {} |", class.name(), row.join(" | "));
        }
        let _ = writeln!(
            out,
            "\n## Single ordinary creatures by level band\n\nMedian TTK s / death rate / mean damage taken % / mean downtime share %.\n"
        );
        let _ = writeln!(
            out,
            "| Class | L1–2 | L3–4 | L5–6 |\n| --- | --- | --- | --- |"
        );
        for &class in PlayerClass::VARIANTS {
            let row: Vec<String> = ["1-2", "3-4", "5-6"]
                .iter()
                .map(|band| {
                    let cells: Vec<&CellResult> = results
                        .iter()
                        .filter(|result| {
                            let cell = &result.cell;
                            cell.class == class
                                && cell.tier == Tier::Normal
                                && cell.pull == 1
                                && cell.band() == *band
                        })
                        .collect();
                    if cells.is_empty() {
                        return "—".into();
                    }
                    let ttk = median(cells.iter().filter_map(|result| result.ttk_s).collect());
                    let (deaths, fights) = cells.iter().fold((0, 0), |(d, f), result| {
                        (d + result.deaths, f + result.fights)
                    });
                    let taken = mean(cells.iter().map(|result| result.damage_taken_pct));
                    let downtime = mean(cells.iter().filter_map(|result| result.downtime_share));
                    format!(
                        "{} / {}% / {} / {}",
                        ttk.map_or("—".into(), |ttk| format!("{ttk:.1}")),
                        round(f64::from(deaths) * 100.0 / f64::from(fights.max(1))),
                        taken.map_or("—".into(), |value| format!("{value:.0}")),
                        downtime.map_or("—".into(), |value| format!("{value:.0}")),
                    )
                })
                .collect();
            let _ = writeln!(out, "| {} | {} |", class.name(), row.join(" | "));
        }
        let _ = writeln!(
            out,
            "\n## Resource flow and downtime per class\n\nMeans over single ordinary fights: resource spent and gained per fight, resource left, rest after a win, downtime share, and health and mana regained per second of rest.\n"
        );
        let _ = writeln!(
            out,
            "| Class | Resource | Spent | Gained | Left | Rest s | Downtime % | Health/s resting | Mana/s resting | Abilities/fight | Swings/fight |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
        );
        for &class in PlayerClass::VARIANTS {
            let cells: Vec<&CellResult> = results
                .iter()
                .filter(|result| {
                    result.cell.class == class
                        && result.cell.tier == Tier::Normal
                        && result.cell.pull == 1
                })
                .collect();
            let field = |get: &dyn Fn(&CellResult) -> Option<f64>| {
                mean(cells.iter().filter_map(|result| get(result)))
                    .map_or("—".into(), |value| format!("{value:.1}"))
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                class.name(),
                cells.first().map_or("—", |result| result.resource),
                field(&|result| Some(result.resource_spent)),
                field(&|result| Some(result.resource_gained)),
                field(&|result| Some(result.resource_end)),
                field(&|result| result.rest_s),
                field(&|result| result.downtime_share),
                field(&|result| result.health_regen_per_s),
                field(&|result| result.mana_regen_per_s),
                field(&|result| Some(result.abilities_per_fight)),
                field(&|result| Some(result.swings_per_fight)),
            );
        }
        let _ = writeln!(
            out,
            "\n## Creature templates\n\nEvery class together, single fights: median TTK s, death rate, mean damage taken %.\n"
        );
        let _ = writeln!(
            out,
            "| Template | Family | Tier | Level | Health | TTK s | Deaths | Damage taken % |\n| --- | --- | --- | --- | --- | --- | --- | --- |"
        );
        let mut templates: BTreeMap<(u8, u32), Vec<&CellResult>> = BTreeMap::new();
        for result in results.iter().filter(|result| result.cell.pull == 1) {
            templates
                .entry((result.cell.level, result.cell.template))
                .or_default()
                .push(result);
        }
        for cells in templates.values() {
            let cell = &cells[0].cell;
            let ttk = median(cells.iter().filter_map(|result| result.ttk_s).collect());
            let (deaths, fights) = cells.iter().fold((0, 0), |(d, f), result| {
                (d + result.deaths, f + result.fights)
            });
            let taken = mean(cells.iter().map(|result| result.damage_taken_pct)).unwrap_or(0.0);
            let _ = writeln!(
                out,
                "| {} ({}) | {} | {} | {} | {} | {} | {}% | {:.0} |",
                cell.name,
                cell.template,
                cell.family,
                cell.tier.name(),
                cell.level,
                cell.creature_health,
                ttk.map_or("—".into(), |ttk| format!("{ttk:.1}")),
                round(f64::from(deaths) * 100.0 / f64::from(fights.max(1))),
                taken,
            );
        }
        let _ = writeln!(
            out,
            "\n## Outliers\n\n{} cells fall outside their band; the 40 furthest out:\n",
            self.outliers.len()
        );
        let _ = writeln!(
            out,
            "| Fight | Metric | Value | Target | Severity |\n| --- | --- | --- | --- | --- |"
        );
        for outlier in self.outliers.iter().take(40) {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {:.2} |",
                outlier.label, outlier.metric, outlier.value, outlier.target, outlier.severity
            );
        }
        let mut by_metric: BTreeMap<&str, usize> = BTreeMap::new();
        for outlier in &self.outliers {
            *by_metric.entry(outlier.metric).or_default() += 1;
        }
        let counts: Vec<String> = by_metric
            .iter()
            .map(|(metric, count)| format!("{metric}: {count}"))
            .collect();
        let _ = writeln!(out, "\nBy metric: {}.", counts.join(", "));
        out
    }
}

/// Every cell as one CSV row.
#[must_use]
pub fn csv(results: &[CellResult]) -> String {
    let mut out = String::from(
        "class,level,gear,template,name,family,tier,creature_health,pull,fights,wins,deaths,timeouts,ttk_s,damage_taken_pct,health_left_pct,resource,resource_max,resource_spent,resource_gained,resource_end,rest_s,rest_capped,downtime_share_pct,health_regen_per_s,mana_regen_per_s,abilities_per_fight,swings_per_fight\n",
    );
    let optional = |value: Option<f64>| value.map_or(String::new(), |value| format!("{value}"));
    for result in results {
        let cell = &result.cell;
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            cell.class.name(),
            cell.level,
            cell.gear.name(),
            cell.template,
            cell.name,
            cell.family,
            cell.tier.name(),
            cell.creature_health,
            cell.pull,
            result.fights,
            result.wins,
            result.deaths,
            result.timeouts,
            optional(result.ttk_s),
            result.damage_taken_pct,
            optional(result.health_left_pct),
            result.resource,
            result.resource_max,
            result.resource_spent,
            result.resource_gained,
            result.resource_end,
            optional(result.rest_s),
            result.rest_capped,
            optional(result.downtime_share),
            optional(result.health_regen_per_s),
            optional(result.mana_regen_per_s),
            result.abilities_per_fight,
            result.swings_per_fight,
        );
    }
    out
}

/// Deaths and damage taken by unskilled bots beside skilled ones (#1770), which roll from
/// charges and heavy blows, walk out of footprints and hold casts a blow would land on: per
/// class and fight, then per creature template alone. `unskilled` and `skilled` hold the same
/// cells in the same order.
#[must_use]
pub fn skill_comparison(unskilled: &[CellResult], skilled: &[CellResult]) -> String {
    let deaths = |results: &[&CellResult]| {
        let (deaths, fights) = results.iter().fold((0, 0), |(d, f), result| {
            (d + result.deaths, f + result.fights)
        });
        round(f64::from(deaths) * 100.0 / f64::from(fights.max(1)))
    };
    let taken = |results: &[&CellResult]| {
        mean(results.iter().map(|result| result.damage_taken_pct)).map_or(0.0, round)
    };
    let mut out = String::from(
        "\n## Skilled against unskilled play (#1770)\n\nThe same matrix played twice: unskilled bots (the sheet above) stand in every blow; skilled bots roll sideways as a charge or heavy blow is about to land (inside the roll's invulnerable window), walk out of a special's ground footprint and hold a cast a pending blow would land on before it finished. Death rate over every fight, unskilled → skilled.\n\n",
    );
    type Select = Box<dyn Fn(&Cell) -> bool>;
    let columns: Vec<(&str, Select)> = vec![
        (
            "normal ×1",
            Box::new(|cell: &Cell| cell.tier == Tier::Normal && cell.pull == 1),
        ),
        (
            "normal ×2",
            Box::new(|cell: &Cell| cell.tier == Tier::Normal && cell.pull == 2),
        ),
        (
            "normal ×3",
            Box::new(|cell: &Cell| cell.tier == Tier::Normal && cell.pull == 3),
        ),
        ("heavy ×1", Box::new(|cell: &Cell| cell.tier == Tier::Heavy)),
        ("elite ×1", Box::new(|cell: &Cell| cell.tier == Tier::Elite)),
    ];
    let header: Vec<&str> = columns.iter().map(|(name, _)| *name).collect();
    let _ = writeln!(
        out,
        "| Class | {} |\n| --- |{}",
        header.join(" | "),
        " --- |".repeat(header.len())
    );
    for &class in PlayerClass::VARIANTS {
        let row: Vec<String> = columns
            .iter()
            .map(|(_, select)| {
                let select = |cell: &Cell| cell.class == class && select(cell);
                let before = pick(unskilled, &select);
                if before.is_empty() {
                    return "—".into();
                }
                format!(
                    "{}% → {}%",
                    deaths(&before),
                    deaths(&pick(skilled, &select))
                )
            })
            .collect();
        let _ = writeln!(out, "| {} | {} |", class.name(), row.join(" | "));
    }
    let _ = writeln!(
        out,
        "\nPer creature alone, over every class and level: death rate and mean damage taken (% of maximum health), unskilled → skilled.\n\n| Creature | Tier | Deaths | Damage taken % |\n| --- | --- | --- | --- |"
    );
    let mut templates: Vec<(u32, String, Tier)> = unskilled
        .iter()
        .filter(|result| result.cell.pull == 1)
        .map(|result| {
            (
                result.cell.template,
                result.cell.name.clone(),
                result.cell.tier,
            )
        })
        .collect();
    templates.sort();
    templates.dedup_by_key(|(template, ..)| *template);
    for (template, name, tier) in templates {
        let select = |cell: &Cell| cell.template == template && cell.pull == 1;
        let before = pick(unskilled, &select);
        let after = pick(skilled, &select);
        let _ = writeln!(
            out,
            "| {name} | {} | {}% → {}% | {} → {} |",
            tier.name(),
            deaths(&before),
            deaths(&after),
            taken(&before),
            taken(&after),
        );
    }
    out
}

/// The results whose cell `select` picks.
fn pick<'a>(results: &'a [CellResult], select: &dyn Fn(&Cell) -> bool) -> Vec<&'a CellResult> {
    results
        .iter()
        .filter(|result| select(&result.cell))
        .collect()
}
