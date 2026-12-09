//! Who is ahead in a one-on-one game, read as each player's chance of winning it, and how many
//! bases that lead is worth.
//!
//! A player's standing is one number, their score: what everything they own and are making cost,
//! less what they started the game with, with gas at half the worth of minerals, plus part of their
//! unspent bank and a fifth of a mineral for every tile of the map they can see. That is what they
//! have mined less what they have lost, with banked money counted at less than its worth. Money
//! banked is worth less than money spent, because it has not yet become anything that mines or
//! fights, and less again from eleven minutes on, by when a big bank is mostly money a player
//! cannot spend; sight is worth something of its own, because a player who sees the map can act on
//! it before the other side knows there is anything to act on.
//!
//! Two scores become a chance of winning through the gap between them, scaled by the square root
//! of their sum: a lead of a few hundred minerals goes a long way in an opening and a short way
//! twenty minutes in, and scaling by the sum itself would undo too much of that. The scaled gap
//! turns into a chance by a logistic curve whose steepness and offset are the matchup's own and
//! move with the game's clock. A lead decides less late than early, and which race needs to be
//! ahead to be even shifts as a game goes on: with the workers and armies a game usually has by
//! then, a zerg facing a terran needs a lead until nearly fourteen minutes and can afford to trail
//! after. In every matchup but a zerg or a protoss mirror, what each side has left to mine at its
//! own town halls counts as well, from eight minutes on, which their scores alone miss.
//!
//! What a side's money became counts beyond what it cost, counting only finished units: a unit
//! still being made is in a score at its cost, but not yet among a side's workers or its army.
//! Between two players of one race, the one with more army supply on the same score is ahead:
//! between protoss more so as the game goes on, between zergs most around thirteen minutes, between
//! terrans most around eight. Between two races, each side's workers and army supply carry weights
//! of their own: against a zerg, a terran whose same score is more army is the better placed, and
//! after eight minutes one whose score is more workers the worse.
//!
//! Every constant here is a logistic fit of who won against these readings, taken from
//! ShieldBattery's one-on-one games at every minute from two to twenty. A chance assumes good play,
//! the way a position is judged on the moves a strong player would make: each curve's steepness and
//! offset are fitted as moving with the two players' rating and read as for two players rated 1830,
//! the average of games between players rated 1750 or more, who turn a lead into a win more surely
//! than most. A steepness or offset that would change sign on the way to that rating stops at zero,
//! and the weights of workers, army and minerals left are the same at every rating. Nothing here
//! holds for a game with more than two players, which is why only a one-on-one is read at all.

use crate::observer::RaceView;
use crate::playback_controls::{FASTEST_SPEED_INDEX, FRAME_DELAY_MS};

/// What a tile of the map in a player's sight is worth to their score.
const TILE_SEEN_WORTH: f32 = 0.2;

/// How much of a player's unspent bank counts toward their score, early and late.
const BANK_WORTH: (f32, f32) = (0.5, 0.25);

/// The minutes between which a bank's worth falls from the first of [`BANK_WORTH`] to the second,
/// in a straight line.
const BANK_WORTH_FALLS: (f32, f32) = (9.0, 11.0);

/// The power of the two scores' sum that the gap between them is divided by.
const SIZE_POWER: f32 = 0.5;

/// The minutes of game time each matchup's curve is given at. Between two of them a curve is read
/// off the straight line joining them; before the first and past the last it holds still.
const CURVE_MINUTES: [f32; 10] = [2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 13.0, 16.0, 20.0];

/// How the minerals left at each side's town halls come to count, in a matchup whose curve gives
/// them any weight: from nothing at the first of these minutes to all of
/// [`MatchupCurve::minerals_left`] at the second.
const MINERALS_LEFT_GROWS: (f32, f32) = (8.0, 10.0);

/// The minutes of game time the weights in [`Counts`] are given at, read between and past them the
/// way a curve is.
const COUNT_MINUTES: [f32; 4] = [4.0, 8.0, 13.0, 20.0];

/// What the makeup of each side adds to a matchup's curve, beyond the cost its score already
/// counts, by weights given at each of [`COUNT_MINUTES`].
enum Counts {
    /// Between two races: each side's workers and army supply, each with a weight of its own, the
    /// second race's taken from the first's log odds.
    EachSide {
        first_workers: [f32; COUNT_MINUTES.len()],
        second_workers: [f32; COUNT_MINUTES.len()],
        first_army: [f32; COUNT_MINUTES.len()],
        second_army: [f32; COUNT_MINUTES.len()],
    },
    /// Between two of one race: the gap in army supply, scaled the way the scores' gap is.
    ArmyGap([f32; COUNT_MINUTES.len()]),
}

/// How a matchup's scaled gap becomes the chance of winning of the first race it names, at each of
/// [`CURVE_MINUTES`]: the logistic of `slope * gap + offset`. The offset is how the first race fares
/// with no lead; the gap at which it is even is `-offset / slope`.
struct MatchupCurve {
    slope: [f32; CURVE_MINUTES.len()],
    /// Nothing at every minute in a mirror, which is even on even scores.
    offset: [f32; CURVE_MINUTES.len()],
    /// How far into a game the reading begins, in minutes: the first minute by which the score
    /// sorts the eventual winner above the loser about two times in three. Before then nothing is
    /// read rather than a chance that would look like a finding.
    reads_from: f32,
    /// What the scaled gap in minerals left at each side's town halls adds to the curve once it
    /// counts in full (see [`MINERALS_LEFT_GROWS`]).
    minerals_left: f32,
    counts: Counts,
}

/// The offsets of a mirror's curve.
const EVEN: [f32; CURVE_MINUTES.len()] = [0.0; CURVE_MINUTES.len()];

/// A curve read from four minutes on, which gives minerals left no weight.
const fn curve(
    slope: [f32; CURVE_MINUTES.len()],
    offset: [f32; CURVE_MINUTES.len()],
    counts: Counts,
) -> MatchupCurve {
    MatchupCurve {
        slope,
        offset,
        reads_from: 4.0,
        minerals_left: 0.0,
        counts,
    }
}

const ZERG_TERRAN: MatchupCurve = MatchupCurve {
    minerals_left: 0.00242,
    ..curve(
        [
            0.0000, 0.1091, 0.1934, 0.2288, 0.1789, 0.1968, 0.1797, 0.1634, 0.1532, 0.1475,
        ],
        [
            0.484, 0.567, 0.691, 0.878, 0.516, 0.221, -0.714, -1.670, -0.644, 0.199,
        ],
        Counts::EachSide {
            first_workers: [-0.0061, 0.0065, 0.0082, 0.0139],
            second_workers: [0.0474, -0.0007, -0.0343, -0.0131],
            first_army: [0.0379, -0.0090, -0.0026, 0.0026],
            second_army: [0.0578, 0.0325, 0.0067, 0.0123],
        },
    )
};

const ZERG_PROTOSS: MatchupCurve = MatchupCurve {
    minerals_left: 0.00418,
    ..curve(
        [
            0.0078, 0.1087, 0.2222, 0.2383, 0.2093, 0.2129, 0.1696, 0.1478, 0.1361, 0.1219,
        ],
        [
            0.686, 0.859, 1.284, 1.515, 1.463, 1.205, 0.402, -0.018, 0.750, 0.766,
        ],
        Counts::EachSide {
            first_workers: [0.0221, 0.0094, 0.0029, -0.0157],
            second_workers: [0.0658, -0.0004, -0.0146, -0.0218],
            first_army: [0.0798, -0.0051, -0.0013, 0.0034],
            second_army: [-0.0058, 0.0193, 0.0133, 0.0116],
        },
    )
};

const PROTOSS_TERRAN: MatchupCurve = MatchupCurve {
    minerals_left: 0.00293,
    ..curve(
        [
            0.0877, 0.1167, 0.2119, 0.1935, 0.1893, 0.1963, 0.1721, 0.1509, 0.1321, 0.1297,
        ],
        [
            -0.266, -0.266, -0.507, -0.642, -0.764, -1.537, -1.722, -1.729, -1.416, -1.305,
        ],
        Counts::EachSide {
            first_workers: [0.0132, 0.0147, -0.0178, -0.0157],
            second_workers: [0.0205, 0.0073, -0.0202, -0.0092],
            first_army: [0.0174, 0.0070, 0.0044, 0.0124],
            second_army: [0.0646, 0.0190, 0.0096, 0.0129],
        },
    )
};

const TERRAN_TERRAN: MatchupCurve = MatchupCurve {
    // A terran mirror's fourth minute sorts winners from losers worse than any other matchup's.
    reads_from: 5.0,
    minerals_left: 0.00610,
    ..curve(
        [
            0.0062, 0.1387, 0.1547, 0.2265, 0.2163, 0.1856, 0.1388, 0.1432, 0.1129, 0.1048,
        ],
        EVEN,
        Counts::ArmyGap([0.0074, 0.1875, 0.0443, 0.1163]),
    )
};

const PROTOSS_PROTOSS: MatchupCurve = curve(
    [
        0.0908, 0.1034, 0.1736, 0.1799, 0.2106, 0.2014, 0.1761, 0.1626, 0.1472, 0.2117,
    ],
    EVEN,
    Counts::ArmyGap([0.1162, 0.1839, 0.2593, 0.2649]),
);

const ZERG_ZERG: MatchupCurve = curve(
    [
        0.0000, 0.1474, 0.2665, 0.2899, 0.3377, 0.2914, 0.2295, 0.1916, 0.1266, 0.1862,
    ],
    EVEN,
    Counts::ArmyGap([0.1477, 0.2266, 0.2545, 0.1430]),
);

/// How many minutes of game time `frame` is into a game, at the fastest speed, which
/// ShieldBattery's games are played at.
pub fn minutes(frame: u32) -> f32 {
    frame as f32 * FRAME_DELAY_MS[FASTEST_SPEED_INDEX as usize] as f32 / 60_000.0
}

/// How far `minutes` has come from the first of two minutes to the second, from 0 to 1: 0 before
/// the first, 1 past the second.
fn ramp(minutes: f32, (from, to): (f32, f32)) -> f32 {
    ((minutes - from) / (to - from)).clamp(0.0, 1.0)
}

/// How much of a player's unspent bank counts toward their score `minutes` into the game.
fn bank_worth(minutes: f32) -> f32 {
    let (early, late) = BANK_WORTH;
    early + (late - early) * ramp(minutes, BANK_WORTH_FALLS)
}

/// What a player of each race starts the game with, valued the way the score values it: four
/// workers and a town hall, and for a zerg an overlord too, whose hatchery is valued with the drone
/// every other zerg building is made of; and the 50 minerals every player starts with. A score
/// counts what was mined less what was lost, and none of this was mined.
///
/// What a player has mined, less what they have lost, is everything they own and have banked less
/// what they started with: every mineral and gas they ever had is one of the three. So a score is
/// read off what is on the board, which is all a running game shows of it.
fn starting_worth(race: RaceView) -> Option<f32> {
    const STARTING_MINERALS: f32 = 50.0;
    match race {
        RaceView::Zerg => Some(4.0 * 50.0 + 350.0 + 100.0 + STARTING_MINERALS),
        RaceView::Terran | RaceView::Protoss => Some(4.0 * 50.0 + 400.0 + STARTING_MINERALS),
        RaceView::Random => None,
    }
}

/// One player's side of a one-on-one game: what their chance of winning is read from.
#[derive(Copy, Clone, Debug)]
pub struct Side {
    pub race: RaceView,
    /// What everything they own cost, all told: every unit and building standing or being made,
    /// an egg as what hatches from it, a building partway through a morph as what it becomes, every
    /// unit paid for in a queue, and every upgrade and technology researched or underway. In
    /// minerals, with gas counted at half.
    pub owned: f32,
    /// What they have not spent, counted the same way.
    pub bank: f32,
    pub tiles_seen: u32,
    /// The minerals left in every field whose nearest working town hall is theirs and close
    /// enough to mine it from.
    pub minerals_left: f32,
    /// How many finished workers they own.
    pub workers: u32,
    /// The supply of their finished units that are not workers, in the supply the game shows: half
    /// for a zergling.
    pub army_supply: f32,
}

impl Side {
    /// Their score `minutes` into the game. `None` for a race not yet known, whose starting units
    /// are not either.
    fn score(&self, minutes: f32) -> Option<f32> {
        Some(
            self.owned - starting_worth(self.race)?
                + bank_worth(minutes) * self.bank
                + TILE_SEEN_WORTH * self.tiles_seen as f32,
        )
    }
}

/// The curve for a player of `race` facing one of `opponent`, and which way round it is read: 1
/// where `race` is the first race the curve names, -1 where it is the second. `None` while either
/// race is still a random pick.
fn matchup(race: RaceView, opponent: RaceView) -> Option<(&'static MatchupCurve, f32)> {
    use RaceView::*;
    let curve = match (race, opponent) {
        (Random, _) | (_, Random) => return None,
        (Zerg, Zerg) => (&ZERG_ZERG, 1.0),
        (Terran, Terran) => (&TERRAN_TERRAN, 1.0),
        (Protoss, Protoss) => (&PROTOSS_PROTOSS, 1.0),
        (Zerg, Terran) => (&ZERG_TERRAN, 1.0),
        (Terran, Zerg) => (&ZERG_TERRAN, -1.0),
        (Zerg, Protoss) => (&ZERG_PROTOSS, 1.0),
        (Protoss, Zerg) => (&ZERG_PROTOSS, -1.0),
        (Protoss, Terran) => (&PROTOSS_TERRAN, 1.0),
        (Terran, Protoss) => (&PROTOSS_TERRAN, -1.0),
    };
    Some(curve)
}

/// What `values`, given at each of `given_at`'s minutes, are `minutes` into a game: on the straight
/// line between the two given minutes it falls between, and held still before the first and past
/// the last.
fn at_minutes<const N: usize>(given_at: &[f32; N], values: &[f32; N], minutes: f32) -> f32 {
    let after = given_at.partition_point(|&minute| minute <= minutes);
    if after == 0 {
        return values[0];
    }
    if after == N {
        return values[after - 1];
    }
    let along = ramp(minutes, (given_at[after - 1], given_at[after]));
    values[after - 1] + (values[after] - values[after - 1]) * along
}

impl Counts {
    /// What the two sides' makeup adds to the log odds of `player` beating `opponent`, `minutes`
    /// into the game, with the curve read `way` round (see [`matchup`]).
    fn log_odds(&self, minutes: f32, way: f32, player: &Side, opponent: &Side) -> f32 {
        let at =
            |weights: &[f32; COUNT_MINUTES.len()]| at_minutes(&COUNT_MINUTES, weights, minutes);
        match self {
            Counts::ArmyGap(weights) => {
                at(weights) * scaled_gap(player.army_supply, opponent.army_supply)
            }
            Counts::EachSide {
                first_workers,
                second_workers,
                first_army,
                second_army,
            } => {
                let (first, second) = match way > 0.0 {
                    true => (player, opponent),
                    false => (opponent, player),
                };
                way * (at(first_workers) * first.workers as f32
                    - at(second_workers) * second.workers as f32
                    + at(first_army) * first.army_supply
                    - at(second_army) * second.army_supply)
            }
        }
    }
}

/// The gap between two amounts, scaled by the square root of their sum, counted as at least one.
fn scaled_gap(mine: f32, theirs: f32) -> f32 {
    (mine - theirs) / (mine + theirs).max(1.0).powf(SIZE_POWER)
}

/// The log odds of `player` beating `opponent`, `minutes` into the game: `ln(p / (1 - p))` for their
/// chance `p` of winning.
///
/// `None` while either race is a random pick still to resolve, before the matchup's reading begins,
/// or where the two scores do not add up to anything to measure a gap against, which only a game
/// in its first seconds comes near.
pub fn log_odds(minutes: f32, player: Side, opponent: Side) -> Option<f32> {
    let (curve, way) = matchup(player.race, opponent.race)?;
    let (score, opponent_score) = (player.score(minutes)?, opponent.score(minutes)?);
    if minutes < curve.reads_from || score + opponent_score <= 0.0 {
        return None;
    }
    Some(
        at_minutes(&CURVE_MINUTES, &curve.slope, minutes) * scaled_gap(score, opponent_score)
            + way * at_minutes(&CURVE_MINUTES, &curve.offset, minutes)
            + curve.minerals_left
                * ramp(minutes, MINERALS_LEFT_GROWS)
                * scaled_gap(player.minerals_left, opponent.minerals_left)
            + curve.counts.log_odds(minutes, way, &player, &opponent),
    )
}

/// The workers a base counts: one on each of its 8 mineral fields and 3 on its gas.
const BASE_WORKERS: u32 = 11;

/// The minerals a fresh base's 8 fields hold, 1,500 each.
const BASE_MINERALS_LEFT: f32 = 12_000.0;

/// What a base costs a player of `race`, workers and all, counted as a score counts it: its town
/// hall and gas building (a Hatchery and Extractor each with the Drone it was) and
/// [`BASE_WORKERS`] workers at 50 each.
fn base_cost(race: RaceView) -> Option<f32> {
    let workers = BASE_WORKERS as f32 * 50.0;
    match race {
        RaceView::Zerg => Some(300.0 + 50.0 + 25.0 + 50.0 + workers),
        RaceView::Terran => Some(400.0 + 100.0 + workers),
        RaceView::Protoss => Some(400.0 + 75.0 + workers),
        RaceView::Random => None,
    }
}

/// `side` with one more established base: its town hall, gas building and [`BASE_WORKERS`] workers
/// at cost, those workers counted, and a fresh base's minerals left to mine.
fn with_base(side: Side) -> Option<Side> {
    Some(Side {
        owned: side.owned + base_cost(side.race)?,
        workers: side.workers + BASE_WORKERS,
        minerals_left: side.minerals_left + BASE_MINERALS_LEFT,
        ..side
    })
}

/// How many bases `first` is ahead of `second`, `minutes` into the game, behind where negative:
/// their log odds of winning over what one more established base ([`with_base`]) would add to the
/// trailing player's. A lead of one base is one the trailing player would close with one more base
/// of their own, so two players alike but for one base are a base apart exactly. `None` where
/// [`log_odds`] reads nothing, and where one more base would not raise the trailing player's log
/// odds, which the curves' weights make no game come near.
pub fn lead_in_bases(minutes: f32, first: Side, second: Side) -> Option<f32> {
    let lead = log_odds(minutes, first, second)?;
    let (trailing, leading) = match lead >= 0.0 {
        true => (second, first),
        false => (first, second),
    };
    // A player's log odds are the other's negated, so the trailing player's stand at -|lead|.
    let base = log_odds(minutes, with_base(trailing)?, leading)? + lead.abs();
    (base > 0.0).then(|| lead / base)
}

/// Points the graph writes a lead of one base as, so that a lead written as a whole number is read
/// to a tenth of a base.
pub const POINTS_PER_BASE: f32 = 10.0;

/// [`lead_in_bases`] as the graph writes it: [`POINTS_PER_BASE`] points to a base.
pub fn lead_in_points(minutes: f32, first: Side, second: Side) -> Option<f32> {
    lead_in_bases(minutes, first, second).map(|bases| bases * POINTS_PER_BASE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RACES: [RaceView; 3] = [RaceView::Zerg, RaceView::Terran, RaceView::Protoss];

    /// The chance, from 0 to 1, that `player` beats `opponent`: what [`log_odds`] says, as the
    /// chance it is.
    fn win_chance(minutes: f32, player: Side, opponent: Side) -> Option<f32> {
        let log_odds = log_odds(minutes, player, opponent)?;
        Some(1.0 / (1.0 + (-log_odds).exp()))
    }

    fn close(left: f32, right: f32) -> bool {
        (left - right).abs() < 1e-5
    }

    /// A side whose score is `score`, all of it in what they own, and who has no units.
    fn side(race: RaceView, score: f32) -> Side {
        Side {
            race,
            owned: score + starting_worth(race).unwrap_or(0.0),
            bank: 0.0,
            tiles_seen: 0,
            minerals_left: 0.0,
            workers: 0,
            army_supply: 0.0,
        }
    }

    /// `side`, with `workers` workers and `army` supply in everything else.
    fn side_with(race: RaceView, score: f32, workers: u32, army: f32) -> Side {
        Side {
            workers,
            army_supply: army,
            ..side(race, score)
        }
    }

    #[test]
    fn two_players_alike_but_for_a_base_are_one_base_apart() {
        for race in RACES {
            let trailing = Side {
                minerals_left: 9000.0,
                ..side_with(race, 7000.0, 35, 30.0)
            };
            let leading = with_base(trailing).unwrap();
            for minutes in [6.0, 11.0, 18.0] {
                let ahead = lead_in_bases(minutes, leading, trailing).unwrap();
                let behind = lead_in_bases(minutes, trailing, leading).unwrap();
                assert!(close(ahead, 1.0), "{race:?} at {minutes}: {ahead}");
                assert!(close(behind, -1.0), "{race:?} at {minutes}: {behind}");
                let points = lead_in_points(minutes, leading, trailing).unwrap();
                assert!(
                    (points - 10.0).abs() < 1e-4,
                    "{race:?} at {minutes}: {points}"
                );
            }
        }
    }

    #[test]
    fn a_base_costs_its_hall_gas_building_and_workers() {
        assert_eq!(
            base_cost(RaceView::Zerg),
            Some(300.0 + 50.0 + 25.0 + 50.0 + 550.0)
        );
        assert_eq!(base_cost(RaceView::Terran), Some(400.0 + 100.0 + 550.0));
        assert_eq!(base_cost(RaceView::Protoss), Some(400.0 + 75.0 + 550.0));
        assert_eq!(base_cost(RaceView::Random), None);
    }

    #[test]
    fn between_two_races_a_lead_in_bases_is_the_others_negated() {
        let zerg = Side {
            minerals_left: 9000.0,
            ..side_with(RaceView::Zerg, 7600.0, 38, 26.0)
        };
        let terran = Side {
            minerals_left: 7000.0,
            ..side_with(RaceView::Terran, 7000.0, 44, 30.0)
        };
        for minutes in [6.0, 11.0, 18.0] {
            let zergs = lead_in_bases(minutes, zerg, terran).unwrap();
            let terrans = lead_in_bases(minutes, terran, zerg).unwrap();
            assert!(
                close(zergs, -terrans),
                "at {minutes}: {zergs} and {terrans}"
            );
            // The lead over what one more base would bring whoever trails, as log odds count both.
            let lead = log_odds(minutes, zerg, terran).unwrap();
            let (trailing, leading) = if lead >= 0.0 {
                (terran, zerg)
            } else {
                (zerg, terran)
            };
            let base = log_odds(minutes, with_base(trailing).unwrap(), leading).unwrap()
                - log_odds(minutes, trailing, leading).unwrap();
            assert!(
                close(zergs, lead / base),
                "at {minutes}: {zergs} against {}",
                lead / base
            );
        }
    }

    #[test]
    fn a_base_counts_for_less_as_a_game_grows() {
        let worth = |minutes: f32, score: f32, workers: u32| {
            let zerg = side_with(RaceView::Zerg, score, workers, 20.0);
            let terran = side_with(RaceView::Terran, score, workers, 20.0);
            log_odds(minutes, with_base(zerg).unwrap(), terran).unwrap()
                - log_odds(minutes, zerg, terran).unwrap()
        };
        let (early, late) = (worth(6.0, 4500.0, 24), worth(16.0, 16_000.0, 50));
        assert!(early > late && late > 0.0, "{early} then {late}");
    }

    #[test]
    fn a_frame_is_42_milliseconds_of_game() {
        assert!(close(minutes(10_000), 7.0));
    }

    #[test]
    fn a_score_counts_what_was_paid_for_part_of_the_bank_and_the_sight() {
        let start = |race: RaceView, owned: f32, tiles_seen: u32| Side {
            race,
            owned,
            bank: 50.0,
            tiles_seen,
            minerals_left: 0.0,
            workers: 4,
            army_supply: 0.0,
        };
        // A terran who has mined nothing and built nothing, on the 50 they began with and seeing 400
        // tiles: half of a bank they were given counts against them, and their sight for them.
        assert_eq!(start(RaceView::Terran, 600.0, 400).score(5.0), Some(55.0));
        // A zerg's start is worth more, an overlord and a drone's worth of hatchery more.
        assert_eq!(start(RaceView::Zerg, 650.0, 0).score(5.0), Some(-25.0));
        assert_eq!(start(RaceView::Random, 650.0, 0).score(5.0), None);
    }

    #[test]
    fn a_bank_counts_for_less_from_nine_minutes_to_eleven() {
        let banker = Side {
            bank: 100.0,
            ..side(RaceView::Terran, 0.0)
        };
        let bank_of_a_hundred = |minutes: f32| banker.score(minutes).unwrap();
        assert!(close(bank_of_a_hundred(9.0), 50.0));
        assert!(close(bank_of_a_hundred(10.0), 37.5));
        assert!(close(bank_of_a_hundred(11.0), 25.0));
        assert!(close(bank_of_a_hundred(25.0), 25.0));
    }

    #[test]
    fn a_gap_is_scaled_by_the_square_root_of_the_two_amounts_together() {
        assert!(close(scaled_gap(5200.0, 4800.0), 4.0));
        assert!(close(scaled_gap(4800.0, 5200.0), -4.0));
        assert!(close(scaled_gap(100.0, 0.0), 10.0));
        assert_eq!(scaled_gap(0.0, 0.0), 0.0);
    }

    #[test]
    fn a_curve_is_read_on_the_line_between_its_minutes_and_holds_past_its_ends() {
        let slope = &ZERG_TERRAN.slope;
        let at = |minutes: f32| at_minutes(&CURVE_MINUTES, slope, minutes);
        assert!(close(at(1.0), slope[0]));
        assert!(close(at(6.0), slope[4]));
        assert!(close(at(7.0), (slope[4] + slope[5]) / 2.0));
        assert!(close(at(20.0), slope[9]));
        assert!(close(at(31.0), slope[9]));
        let weights = [1.0, 2.0, 4.0, 8.0];
        assert!(close(at_minutes(&COUNT_MINUTES, &weights, 10.5), 3.0));
    }

    #[test]
    fn at_one_of_its_minutes_a_chance_is_the_matchups_curve() {
        let total: f32 = 8000.0;
        let gap = 0.3;
        let lead = gap * total.powf(SIZE_POWER);
        let (protoss, terran) = (
            side(RaceView::Protoss, (total + lead) / 2.0),
            side(RaceView::Terran, (total - lead) / 2.0),
        );
        let chance = win_chance(6.0, protoss, terran).unwrap();
        let curve =
            1.0 / (1.0 + (-(PROTOSS_TERRAN.slope[4] * gap + PROTOSS_TERRAN.offset[4])).exp());
        assert!(close(chance, curve), "{chance} against {curve}");
    }

    #[test]
    fn a_mirror_on_equal_scores_is_even() {
        for race in RACES {
            for minutes in [6.0, 9.5, 15.0, 25.0] {
                let even = side(race, 4000.0);
                assert_eq!(win_chance(minutes, even, even), Some(0.5));
            }
        }
    }

    #[test]
    fn the_two_players_chances_add_up_to_certainty() {
        for race in RACES {
            for opponent in RACES {
                for minutes in [5.5, 9.0, 14.0, 30.0] {
                    let player = Side {
                        minerals_left: 4000.0,
                        ..side_with(race, 5200.0, 31, 40.0)
                    };
                    let other = Side {
                        minerals_left: 9000.0,
                        ..side_with(opponent, 4700.0, 44, 26.5)
                    };
                    let one = win_chance(minutes, player, other).unwrap();
                    let two = win_chance(minutes, other, player).unwrap();
                    assert!(
                        close(one + two, 1.0),
                        "{race:?} v {opponent:?} at {minutes}: {one} + {two}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_zerg_needs_a_lead_over_a_terran_early_and_can_trail_late() {
        // On equal scores, with the workers and army supply these games have on average at six
        // minutes and at sixteen.
        let six = win_chance(
            6.0,
            side_with(RaceView::Zerg, 4500.0, 21, 8.0),
            side_with(RaceView::Terran, 4500.0, 28, 10.0),
        );
        let sixteen = win_chance(
            16.0,
            side_with(RaceView::Zerg, 12_000.0, 43, 48.0),
            side_with(RaceView::Terran, 12_000.0, 49, 63.0),
        );
        assert!(six.unwrap() < 0.5, "{six:?}");
        assert!(sixteen.unwrap() > 0.5, "{sixteen:?}");
    }

    #[test]
    fn between_two_races_each_sides_workers_and_army_carry_their_own_weights() {
        let Counts::EachSide {
            first_workers,
            second_workers,
            first_army,
            second_army,
        } = &ZERG_TERRAN.counts
        else {
            panic!("zerg against terran weighs each side's counts");
        };
        // Thirteen minutes is one of the curve's minutes and one of the counts', third of four.
        let (zerg, terran) = (
            side_with(RaceView::Zerg, 9000.0, 38, 37.5),
            side_with(RaceView::Terran, 9000.0, 45, 47.5),
        );
        let log_odds = ZERG_TERRAN.offset[7] + first_workers[2] * 38.0 - second_workers[2] * 45.0
            + first_army[2] * 37.5
            - second_army[2] * 47.5;
        let chance = win_chance(13.0, zerg, terran).unwrap();
        let expected = 1.0 / (1.0 + (-log_odds).exp());
        assert!(close(chance, expected), "{chance} against {expected}");
        let terrans = win_chance(13.0, terran, zerg).unwrap();
        assert!(
            close(terrans, 1.0 - expected),
            "{terrans} against {}",
            1.0 - expected
        );
    }

    #[test]
    fn in_a_mirror_more_army_supply_on_the_same_score_is_ahead() {
        let chance = |race: RaceView, minutes: f32| {
            let armed = side_with(race, 6000.0, 30, 40.0);
            let droned = side_with(race, 6000.0, 40, 30.0);
            win_chance(minutes, armed, droned).unwrap()
        };
        for race in RACES {
            for minutes in [5.0, 8.0, 15.0] {
                assert!(chance(race, minutes) > 0.5, "{race:?} at {minutes}");
            }
        }
        // More so at fifteen minutes than at five between zergs and between protoss; between
        // terrans, most around eight minutes.
        for race in [RaceView::Zerg, RaceView::Protoss] {
            assert!(chance(race, 15.0) > chance(race, 5.0), "{race:?}");
        }
        let terran = |minutes: f32| chance(RaceView::Terran, minutes);
        assert!(terran(8.0) > terran(5.0) && terran(8.0) > terran(15.0));
    }

    #[test]
    fn the_same_lead_decides_less_late_in_a_game() {
        let (ahead, behind) = (
            side(RaceView::Terran, 5200.0),
            side(RaceView::Terran, 4800.0),
        );
        let early = win_chance(5.0, ahead, behind).unwrap();
        let late = win_chance(16.0, ahead, behind).unwrap();
        assert!(early > late && late > 0.5, "{early} then {late}");
    }

    #[test]
    fn a_lead_counts_for_less_as_the_scores_grow() {
        let chance = |ahead: f32, behind: f32| {
            win_chance(
                6.0,
                side(RaceView::Protoss, ahead),
                side(RaceView::Protoss, behind),
            )
            .unwrap()
        };
        let early = chance(2700.0, 2300.0);
        let late = chance(10_200.0, 9800.0);
        assert!(early > late && late > 0.5, "{early} then {late}");
    }

    #[test]
    fn nothing_is_read_before_a_matchups_reading_begins() {
        let (zerg, terran) = (side(RaceView::Zerg, 3000.0), side(RaceView::Terran, 3000.0));
        assert_eq!(win_chance(3.9, zerg, terran), None);
        assert!(win_chance(4.0, zerg, terran).is_some());
        assert_eq!(win_chance(4.9, terran, terran), None);
        assert!(win_chance(5.0, terran, terran).is_some());
    }

    #[test]
    fn minerals_left_count_from_eight_minutes_except_between_zergs_and_between_protoss() {
        let chance = |race: RaceView, opponent: RaceView, minutes: f32, mine: f32, theirs: f32| {
            let player = Side {
                minerals_left: mine,
                ..side(race, 9000.0)
            };
            let other = Side {
                minerals_left: theirs,
                ..side(opponent, 9000.0)
            };
            win_chance(minutes, player, other).unwrap()
        };
        let log_odds = |chance: f32| (chance / (1.0 - chance)).ln();
        for (race, opponent, curve) in [
            (RaceView::Terran, RaceView::Terran, &TERRAN_TERRAN),
            (RaceView::Zerg, RaceView::Terran, &ZERG_TERRAN),
            (RaceView::Zerg, RaceView::Protoss, &ZERG_PROTOSS),
            (RaceView::Protoss, RaceView::Terran, &PROTOSS_TERRAN),
        ] {
            // What a richer side gains over the same game with the minerals shared evenly.
            let gain = |minutes: f32| {
                log_odds(chance(race, opponent, minutes, 12_000.0, 4000.0))
                    - log_odds(chance(race, opponent, minutes, 8000.0, 8000.0))
            };
            assert_eq!(gain(7.9), 0.0, "{race:?} v {opponent:?}");
            let (growing, full) = (gain(9.0), gain(12.0));
            assert!(
                0.0 < growing && growing < full,
                "{race:?} v {opponent:?}: {growing} then {full}"
            );
            let expected = curve.minerals_left * scaled_gap(12_000.0, 4000.0);
            assert!(
                (full - expected).abs() < 1e-3,
                "{race:?} v {opponent:?}: {full} against {expected}"
            );
        }
        for race in [RaceView::Zerg, RaceView::Protoss] {
            assert_eq!(
                chance(race, race, 12.0, 12_000.0, 4000.0),
                chance(race, race, 12.0, 8000.0, 8000.0),
                "{race:?}"
            );
        }
    }

    #[test]
    fn nothing_is_read_for_a_random_pick_or_an_empty_game() {
        assert_eq!(
            win_chance(
                6.0,
                side(RaceView::Random, 100.0),
                side(RaceView::Zerg, 100.0)
            ),
            None
        );
        let empty = side(RaceView::Zerg, 0.0);
        assert_eq!(win_chance(6.0, empty, empty), None);
    }
}
