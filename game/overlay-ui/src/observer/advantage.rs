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
//! then, a zerg facing a terran needs a lead until about fifteen minutes and can afford to trail
//! after. In every matchup but a zerg or a protoss mirror, what each side has left to mine at its
//! own town halls counts as well, from eight minutes on, which their scores alone miss.
//!
//! What a side's money became counts beyond what it cost, counting only finished units: a unit
//! still being made is in a score at its cost, but not yet among a side's workers or its army. So
//! does how its money has been moving lately: what each side has mined and what it has lost in the
//! last minute or two, each worth half as much a minute after it came in and less again later (see
//! [`Recent`]), since a side that is bleeding or mining hard is on its way somewhere its score does
//! not show yet: in every matchup a side's recent losses count against it, and its recent mining
//! for it but between terrans from eight minutes to thirteen, where it counts for next to nothing.
//! And so does what each side's army is and where it stands ([`Armies`]): its supply of each army
//! type its matchup weighs, which says what the army is good against beyond what it cost; its army
//! within twelve tiles of the other side's town halls; and its army among the other side's workers,
//! within ten tiles of any of them, less what defends them there, the other side's army and four
//! supply for each finished Bunker, Sunken Colony or Photon Cannon, which is the threat of losing
//! the workers before any of them is lost. A unit loaded in a transport or bunker counts where that
//! is; a hallucination counts for nothing. And early on, so does each side's opening, the
//! structures it started before the reading begins, as a tree fitted on the games values them
//! ([`opening`]): weighed as the reading begins and again two minutes on (more then between a zerg
//! and a terran, less or even a little the other way in the rest), and then less until it counts
//! for nothing from ten minutes, by when what the opening was for shows in the rest. Between
//! terrans it counts for nothing at all, as the games show it adds nothing there. Each side's
//! scouting counts too, in every matchup and for a while longer than the opening: the share of the
//! other side's standing structures it has had in sight at some sample, which a side under pressure
//! or kept from scouting is short of. It is weighed from the reading's start and falls to nothing
//! by thirteen minutes.
//!
//! Between two players of one race, the one with more army supply on the same score is ahead:
//! between protoss and between zergs most around thirteen minutes, between terrans around eight
//! minutes and twenty, and a little behind at thirteen. Between two races, each side's workers and
//! army supply carry weights of their own: against a zerg, a terran whose same score is more army
//! is the better placed, and after eight minutes one whose score is more workers the worse.
//!
//! Every constant here is a logistic fit of who won against these readings, taken from
//! ShieldBattery's one-on-one games at every minute from two to twenty. A chance assumes good play,
//! the way a position is judged on the moves a strong player would make: each curve's steepness and
//! offset are fitted as moving with the two players' rating and read as for two players rated 1830,
//! the average of games between players rated 1750 or more, who turn a lead into a win more surely
//! than most. A steepness or offset that would change sign on the way to that rating stops at zero,
//! and every other weight (workers, army, recent mining and losses, army types, army near bases,
//! threat, opening, scouting and minerals left) is the same at every rating. Nothing here
//! holds for a game with more than two players, which is why only a one-on-one is read at all.

use crate::observer::RaceView;
use crate::observer::opening::{self, Started};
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

/// The minute by which an opening counts for nothing: the weight on it falls in a straight line
/// from two minutes past the matchup's reading's start to none here.
const OPENING_GONE: f32 = 10.0;

/// The minutes a side's scouting ([`Side::scouted`]) is weighed at after the reading's start: its
/// weight falls in a straight line from the reading's start through each of these to none at the
/// last.
const SCOUTING_FADE: [f32; 3] = [8.0, 10.0, 13.0];

/// The minutes after which what a side mined or lost counts for half as much in [`Recent`].
const RECENT_HALF_LIFE: f32 = 1.0;

/// The army unit types some matchup's curve weighs, by their ids in units.dat: what
/// [`Armies::types`] holds each player's supply of, in this order.
pub const WEIGHED_TYPES: [u16; 28] = [
    0, 2, 3, 5, 8, 9, 11, 30, 32, 34, 37, 38, 39, 43, 46, 47, 58, 60, 61, 65, 66, 67, 68, 69, 71,
    83, 84, 103,
];

/// Workers, by their ids in units.dat: SCV, Drone and Probe.
const WORKERS: [u16; 3] = [7, 41, 64];

/// An egg, a cocoon and a lurker egg, which are no army themselves: what hatches from one counts
/// once it is out.
const EGGS: [u16; 3] = [36, 59, 97];

/// The first building's id in units.dat: every id from it on is a building.
pub const FIRST_BUILDING: u16 = 106;

/// Command Center, Hatchery, Lair, Hive and Nexus.
pub const TOWN_HALLS: [u16; 5] = [106, 131, 132, 133, 154];

/// What holds off an army on the ground among workers: Bunker, Sunken Colony and Photon Cannon.
const GROUND_DEFENSES: [u16; 3] = [125, 146, 162];

/// How far from a town hall, in tiles, an army stands at that base.
const NEAR_BASE_TILES: i32 = 12;

/// How far from a worker, in tiles, an army stands among the workers, or defends them.
const AMONG_WORKERS_TILES: i32 = 10;

/// The army supply, in halves, a finished ground defense among the workers counts as.
const GROUND_DEFENSE_HALVES: u32 = 8;

/// One unit as [`armies`] reads it.
#[derive(Copy, Clone, Debug)]
pub struct Piece {
    pub player: u8,
    /// Its id in units.dat.
    pub unit_id: u16,
    pub completed: bool,
    /// Whether it is in the air: a Command Center lifted off is no base.
    pub airborne: bool,
    /// The tile it stands on: its center's pixel over 32, or the transport's or bunker's it is in.
    pub tile: (i32, i32),
    /// The supply it takes, in halves.
    pub supply: u32,
}

impl Piece {
    /// A finished unit that takes supply and is no worker, egg or building.
    fn is_army(&self) -> bool {
        self.completed
            && self.supply > 0
            && self.unit_id < FIRST_BUILDING
            && !WORKERS.contains(&self.unit_id)
            && !EGGS.contains(&self.unit_id)
    }

    fn is_worker(&self) -> bool {
        self.completed && WORKERS.contains(&self.unit_id)
    }

    fn is_ground_defense(&self) -> bool {
        self.completed && GROUND_DEFENSES.contains(&self.unit_id)
    }

    /// A town hall on the ground, finished or not.
    fn is_base(&self) -> bool {
        !self.airborne && TOWN_HALLS.contains(&self.unit_id)
    }
}

/// Whether two tiles are no more than `tiles` apart.
fn within(a: (i32, i32), b: (i32, i32), tiles: i32) -> bool {
    let (dx, dy) = (a.0 - b.0, a.1 - b.1);
    dx * dx + dy * dy <= tiles * tiles
}

/// What one player's army is made of and where it stands against everyone else's, in the halves of
/// supply the game counts in.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Armies {
    /// Their army supply of each of [`WEIGHED_TYPES`].
    pub types: [u16; WEIGHED_TYPES.len()],
    /// Their army supply within [`NEAR_BASE_TILES`] of another player's town hall.
    pub near_bases: u32,
    /// Their army supply within [`AMONG_WORKERS_TILES`] of another player's finished workers, less
    /// what those players defend their workers with there (their own army, and
    /// [`GROUND_DEFENSE_HALVES`] for each of their finished ground defenses), and never below none.
    pub threat: u32,
}

/// Each of the first `PLAYERS` players' [`Armies`], out of `pieces`, every unit alive but
/// hallucinations, which count for nothing. Against everyone else together, which in a
/// one-on-one is the other player.
pub fn armies<const PLAYERS: usize>(pieces: &[Piece]) -> [Armies; PLAYERS] {
    std::array::from_fn(|player| {
        let player = player as u8;
        let theirs = || pieces.iter().filter(move |piece| piece.player != player);
        let their_bases: Vec<_> = theirs().filter(|p| p.is_base()).map(|p| p.tile).collect();
        let their_workers: Vec<_> = theirs().filter(|p| p.is_worker()).map(|p| p.tile).collect();
        let among_workers = |tile| {
            their_workers
                .iter()
                .any(|&worker| within(tile, worker, AMONG_WORKERS_TILES))
        };
        let mut armies = Armies::default();
        let mut at_workers = 0;
        let mine = pieces.iter().filter(|piece| piece.player == player);
        for piece in mine.filter(|piece| piece.is_army()) {
            if let Some(i) = WEIGHED_TYPES.iter().position(|&id| id == piece.unit_id) {
                armies.types[i] = armies.types[i].saturating_add(piece.supply as u16);
            }
            if their_bases
                .iter()
                .any(|&base| within(piece.tile, base, NEAR_BASE_TILES))
            {
                armies.near_bases += piece.supply;
            }
            if among_workers(piece.tile) {
                at_workers += piece.supply;
            }
        }
        if at_workers == 0 {
            return armies;
        }
        let defended: u32 = theirs()
            .filter(|piece| among_workers(piece.tile))
            .map(|piece| match (piece.is_army(), piece.is_ground_defense()) {
                (true, _) => piece.supply,
                (false, true) => GROUND_DEFENSE_HALVES,
                (false, false) => 0,
            })
            .sum();
        armies.threat = at_workers.saturating_sub(defended);
        armies
    })
}

/// What a side has mined and lost lately, in minerals with gas at half: each amount halving in
/// worth every [`RECENT_HALF_LIFE`] minutes after it came in, so a steady income settles at one
/// over ln 2, about one and a half minutes of it.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Recent {
    pub mined: f32,
    /// What was mined and not kept, as owned or banked: everything that died, at what it cost.
    pub lost: f32,
}

impl Recent {
    /// These sums `minutes` later, through which `mined` more was mined and what is owned and
    /// banked grew by `kept`. What came in over the step is taken as spread evenly over it, each
    /// part faded from when it came, as the fit read every minute between its samples; so a
    /// stretch of game the samples skipped counts for what it would have at a sample a second.
    pub fn after(self, minutes: f32, mined: f32, kept: f32) -> Recent {
        let worth = 0.5f32.powf(minutes / RECENT_HALF_LIFE);
        let spread = match minutes > 0.0 {
            true => (1.0 - worth) * RECENT_HALF_LIFE / (minutes * std::f32::consts::LN_2),
            false => 1.0,
        };
        Recent {
            mined: self.mined * worth + mined * spread,
            lost: self.lost * worth + (mined - kept) * spread,
        }
    }
}

/// What the makeup of each side and its recent mining and losses add to a matchup's curve, beyond
/// the cost its score already counts, by weights given at each of [`COUNT_MINUTES`].
enum Counts {
    /// Between two races: each side's weights of its own, the first race's and then the second's,
    /// the second's taken from the first's log odds.
    EachSide([SideWeights; 2]),
    /// Between two of one race: the gaps in army supply, recent mining and recent losses, each
    /// scaled the way the scores' gap is ([`amounts_gap`]), and the plain gaps in each army type's
    /// supply, the army near bases, the threat, the opening and scouting.
    Gaps {
        army: [f32; COUNT_MINUTES.len()],
        recent_mined: [f32; COUNT_MINUTES.len()],
        recent_lost: [f32; COUNT_MINUTES.len()],
        types: &'static [(u16, [f32; COUNT_MINUTES.len()])],
        near_bases: [f32; COUNT_MINUTES.len()],
        threat: [f32; COUNT_MINUTES.len()],
        opening: [f32; 2],
        scouting: [f32; SCOUTING_FADE.len()],
    },
}

/// The weights on one side's counts in a matchup between two races (see [`Counts::EachSide`]).
struct SideWeights {
    workers: [f32; COUNT_MINUTES.len()],
    army: [f32; COUNT_MINUTES.len()],
    recent_mined: [f32; COUNT_MINUTES.len()],
    recent_lost: [f32; COUNT_MINUTES.len()],
    /// Weights on the supply of each army type named, the others weighing nothing.
    types: &'static [(u16, [f32; COUNT_MINUTES.len()])],
    near_bases: [f32; COUNT_MINUTES.len()],
    threat: [f32; COUNT_MINUTES.len()],
    /// Weights on the opening's value at the reading's start and two minutes on (see
    /// [`OPENING_GONE`]).
    opening: [f32; 2],
    /// Weights on [`Side::scouted`] at the reading's start and each of [`SCOUTING_FADE`] but the
    /// last.
    scouting: [f32; SCOUTING_FADE.len()],
}

impl SideWeights {
    /// What `side`'s counts add to the log odds of the side these weights are for, each weight read
    /// off by `at`, the opening's by `opening` and scouting's by `scouting`.
    fn log_odds(
        &self,
        side: &Side,
        at: impl Fn(&[f32; COUNT_MINUTES.len()]) -> f32,
        opening: impl Fn([f32; 2]) -> f32,
        scouting: impl Fn(&[f32; SCOUTING_FADE.len()]) -> f32,
    ) -> f32 {
        let types: f32 = self
            .types
            .iter()
            .map(|(id, weights)| at(weights) * side.type_supply(*id))
            .sum();
        at(&self.workers) * side.workers as f32
            + at(&self.army) * side.army_supply
            + at(&self.recent_mined) * side.recent.mined
            + at(&self.recent_lost) * side.recent.lost
            + types
            + at(&self.near_bases) * side.near_bases()
            + at(&self.threat) * side.threat()
            + opening(self.opening) * side.opening
            + scouting(&self.scouting) * side.scouted
    }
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
    minerals_left: 0.00455,
    ..curve(
        [
            0.0000, 0.1147, 0.1523, 0.2009, 0.1796, 0.1932, 0.1519, 0.1449, 0.1352, 0.1270,
        ],
        [
            0.023, 0.000, 0.000, 0.127, 0.337, 0.977, -0.253, -1.769, -0.946, -0.370,
        ],
        Counts::EachSide([
            SideWeights {
                workers: [-0.02137, 0.009389, 0.008339, 0.01339],
                army: [0.0257, 0.02891, 0.007194, 0.008857],
                recent_mined: [0.00191, 0.0003789, 0.0005043, 0.0007959],
                recent_lost: [-0.001385, -0.0004566, -0.0004088, -0.000518],
                types: &[
                    (37, [-0.006877, -0.01122, 0.004781, 0.0002743]),
                    (43, [-0.02431, -0.03045, -0.02379, 0.001183]),
                    (38, [0.01321, -0.003553, -0.01061, -0.009331]),
                    (103, [0.01817, 0.01597, -0.0004775, -0.005716]),
                    (47, [-0.0001071, 0.005012, -0.0008487, -0.008021]),
                    (46, [0.0, 0.006496, 0.03924, 0.0006314]),
                    (39, [0.0, 0.02053, 0.007875, -0.0008739]),
                ],
                near_bases: [0.06405, 9.642e-05, 0.01616, 0.02515],
                threat: [0.1912, 0.0224, 0.003777, 0.01435],
                opening: [0.2845, 0.3782],
                scouting: [0.2552, 0.03299, 0.24],
            },
            SideWeights {
                workers: [0.03774, -0.02455, -0.02552, -0.005724],
                army: [0.02156, 0.01595, 0.01293, 0.02378],
                recent_mined: [0.0009834, 0.001161, 0.0003964, 0.0004305],
                recent_lost: [-0.002238, -0.000562, -0.0006153, -0.0004489],
                types: &[
                    (0, [0.002642, 0.01412, -0.00876, -0.007482]),
                    (34, [0.01154, 0.0227, 0.0001818, -0.007496]),
                    (9, [-9.507e-05, 0.007819, 0.03799, 0.002073]),
                    (5, [-0.0005127, -0.0004225, 0.01191, 0.01002]),
                    (2, [-0.008945, 0.002449, 0.004129, -0.007737]),
                    (32, [-0.001743, -0.006882, -0.02481, -0.01875]),
                    (30, [0.0007524, 0.006346, 0.003905, 0.003147]),
                    (3, [0.007002, 0.0009346, -0.004013, 0.02058]),
                    (11, [0.0005217, 0.008094, 0.008781, -0.01427]),
                    (58, [-0.001312, -0.01586, -0.02119, 0.006083]),
                    (8, [-0.009851, -0.03924, -0.01028, 0.0037]),
                ],
                near_bases: [0.09526, 0.001382, 0.03393, -0.003857],
                threat: [0.08583, 0.0606, -0.03935, 0.08444],
                opening: [0.4221, 0.6819],
                scouting: [0.2046, 0.5926, 0.8087],
            },
        ]),
    )
};

const ZERG_PROTOSS: MatchupCurve = MatchupCurve {
    minerals_left: 0.00545,
    ..curve(
        [
            0.0095, 0.1161, 0.1969, 0.1956, 0.1830, 0.1899, 0.1566, 0.1401, 0.1309, 0.0916,
        ],
        [
            0.506, 0.673, 0.980, 1.368, 1.501, 2.001, 0.971, -0.279, 0.346, -0.101,
        ],
        Counts::EachSide([
            SideWeights {
                workers: [0.02893, 0.0162, -0.01149, -0.01848],
                army: [0.08262, 0.003453, 0.004578, 0.006399],
                recent_mined: [0.001851, 0.0008209, 0.000631, 0.0004578],
                recent_lost: [-0.001699, -0.0005074, -0.0002344, -0.000361],
                types: &[
                    (37, [0.005687, 0.01489, 0.01833, 0.006946]),
                    (38, [-0.00889, -0.0006124, -0.008501, -0.01237]),
                    (47, [-0.00103, -0.01338, -0.00423, 0.008104]),
                    (103, [0.001739, 0.01179, -0.007814, -0.009126]),
                    (43, [0.002438, -0.0129, -0.02384, -0.02142]),
                ],
                near_bases: [0.1312, 0.03278, 0.02893, 0.04112],
                threat: [0.06842, 0.3534, -0.01717, 0.6551],
                opening: [0.4706, -0.06906],
                scouting: [0.2094, 0.2867, 0.1806],
            },
            SideWeights {
                workers: [0.0571, -0.0246, -0.0339, -0.03551],
                army: [-0.02797, 0.03093, 0.01458, 0.00258],
                recent_mined: [0.001752, 0.001437, 0.0006654, 0.0007523],
                recent_lost: [-0.001987, -0.0004215, -0.0003826, -0.0005718],
                types: &[
                    (65, [0.01248, -0.008157, -0.01549, -0.0006133]),
                    (60, [-0.004723, -0.01797, -0.02752, -0.0008991]),
                    (67, [0.0002658, 0.01963, 0.03871, 0.003844]),
                    (66, [-0.007736, 0.005207, 0.008216, 0.006216]),
                    (84, [5.003e-06, 0.00112, -0.004165, -0.01337]),
                    (61, [0.001899, 0.002447, 0.01102, 0.002519]),
                    (68, [0.0003103, 0.01588, 0.01015, -0.009897]),
                ],
                near_bases: [0.03497, 0.00475, 0.01185, 0.01427],
                threat: [0.02371, 0.02932, 0.007022, 0.02442],
                opening: [0.592, -0.01979],
                scouting: [0.1057, 0.8235, 0.5761],
            },
        ]),
    )
};

const PROTOSS_TERRAN: MatchupCurve = MatchupCurve {
    minerals_left: 0.00402,
    ..curve(
        [
            0.0994, 0.1323, 0.2000, 0.1917, 0.1880, 0.1768, 0.1406, 0.1178, 0.1019, 0.1135,
        ],
        [
            0.000, 0.000, -0.177, -0.259, -0.336, -0.793, -0.717, -1.117, -0.645, -1.020,
        ],
        Counts::EachSide([
            SideWeights {
                workers: [-0.01018, 0.02124, -0.02529, -0.009373],
                army: [-0.0008953, 0.02314, 0.01787, 0.02082],
                recent_mined: [0.0009928, -1.277e-05, 0.0005932, 0.0006728],
                recent_lost: [-0.00139, -0.0003506, -0.000647, -0.0003797],
                types: &[
                    (66, [-0.000537, -0.01802, -0.02161, -0.00623]),
                    (84, [0.002602, 0.00235, 0.004379, 0.001179]),
                    (65, [-0.02324, -0.01048, -0.02086, -0.01391]),
                    (69, [0.004612, -0.01416, -0.06077, -0.04653]),
                    (83, [0.002591, -0.02724, -0.04497, -0.0214]),
                    (67, [-0.0004962, -0.006302, -0.02842, -0.01644]),
                    (71, [0.0, 0.02546, 0.0544, 0.001916]),
                    (61, [0.01288, 0.02713, -0.001177, -0.00224]),
                ],
                near_bases: [0.07465, 0.01136, 0.02493, 0.01552],
                threat: [0.09211, 0.08944, -0.0007733, 0.02311],
                opening: [0.5836, 0.2489],
                scouting: [0.05455, 0.3429, 0.1554],
            },
            SideWeights {
                workers: [0.03071, 0.009887, -0.02208, -0.01058],
                army: [0.0425, 0.0209, 0.0003583, 0.002254],
                recent_mined: [0.0005342, 0.0002368, 0.0005081, 0.000953],
                recent_lost: [-0.0008006, -5.78e-05, -0.0005551, -0.0003808],
                types: &[
                    (2, [0.001078, -0.003324, 0.00766, 0.00755]),
                    (0, [-0.007255, -0.02036, -0.02461, -0.01687]),
                    (5, [0.01048, 0.00848, 0.008279, 0.02867]),
                    (30, [-0.003163, 0.01391, 0.01105, 0.01551]),
                    (3, [-0.002338, 0.006801, 0.007013, -0.009999]),
                    (9, [-2.868e-05, -0.0006557, 0.0007001, 0.004085]),
                    (11, [-0.000693, -0.01241, -0.008752, -0.001624]),
                ],
                near_bases: [0.113, 0.006147, 0.02799, 0.01157],
                threat: [0.1094, 0.03277, 0.03158, -0.1375],
                opening: [0.5422, 0.2014],
                scouting: [0.2879, 0.6114, 0.6863],
            },
        ]),
    )
};

const TERRAN_TERRAN: MatchupCurve = MatchupCurve {
    // A terran mirror's fourth minute sorts winners from losers worse than any other matchup's.
    reads_from: 5.0,
    minerals_left: 0.00637,
    ..curve(
        [
            0.0000, 0.0992, 0.0960, 0.1671, 0.1863, 0.1932, 0.1417, 0.1464, 0.1089, 0.0851,
        ],
        EVEN,
        Counts::Gaps {
            army: [0.01013, 0.1672, -0.02476, 0.1628],
            recent_mined: [0.08514, -0.004708, -0.001676, 0.02702],
            recent_lost: [-0.02562, -0.002944, -0.02177, -0.02577],
            types: &[
                (0, [-0.02159, -0.04475, -0.03663, -0.00118]),
                (2, [-0.00229, 0.001253, -0.0008645, -0.01493]),
                (3, [-0.00748, 0.002614, 0.009701, -0.01542]),
                (5, [0.01583, 0.02132, 0.009995, 0.01409]),
                (8, [0.02465, -0.037, 0.01379, -0.01358]),
                (11, [-8.911e-05, -0.01029, -0.04644, -0.01504]),
                (30, [0.005663, 0.01728, 0.004311, 0.01285]),
            ],
            near_bases: [0.0782, -0.008058, 0.02818, 0.01617],
            threat: [0.08445, 0.03247, 0.005378, -0.003146],
            opening: [0.0, 0.0],
            scouting: [0.3023, 0.3347, -0.04992],
        },
    )
};

const PROTOSS_PROTOSS: MatchupCurve = curve(
    [
        0.0372, 0.0494, 0.1256, 0.1543, 0.1885, 0.1941, 0.1648, 0.1478, 0.1080, 0.1776,
    ],
    EVEN,
    Counts::Gaps {
        army: [0.07414, 0.3137, 0.404, 0.2928],
        recent_mined: [0.02829, 0.01824, 0.02323, 0.05502],
        recent_lost: [-0.018, -0.01927, -0.01686, -0.06071],
        types: &[
            (61, [0.02206, 0.04054, 0.004202, 0.008194]),
            (65, [-0.005673, -0.0271, -0.01374, -0.01678]),
            (66, [0.001694, -0.03056, -0.0153, -0.009176]),
            (67, [-0.000785, 0.01673, 0.04141, -0.002062]),
            (69, [0.004155, -0.0001837, -0.03036, -0.01824]),
            (83, [0.01651, 0.01764, -0.02453, -0.02559]),
            (84, [0.001817, 0.00167, -0.00277, 0.01433]),
        ],
        near_bases: [0.0003654, 0.01783, 0.00805, 0.01315],
        threat: [0.07134, 0.03542, 0.01253, -0.007492],
        opening: [0.4954, 0.0962],
        scouting: [0.2808, 0.4336, 0.3664],
    },
);

const ZERG_ZERG: MatchupCurve = curve(
    [
        -0.0789, 0.1041, 0.1767, 0.1969, 0.2531, 0.2134, 0.1750, 0.1586, 0.0823, 0.1542,
    ],
    EVEN,
    Counts::Gaps {
        army: [0.05515, 0.2735, 0.5306, 0.3766],
        recent_mined: [0.08584, 0.1174, 0.09097, 0.1401],
        recent_lost: [-0.07644, -0.05806, -0.04665, -0.05343],
        types: &[
            (37, [0.02482, -0.01578, -0.0344, -0.02051]),
            (43, [0.0001827, 0.006452, -0.03356, -0.02494]),
            (47, [0.01027, 0.04693, 0.009957, 0.003917]),
        ],
        near_bases: [0.03459, 0.00321, 0.006617, 0.008402],
        threat: [0.2328, -0.0263, -0.009339, 0.03216],
        opening: [0.8799, 0.5349],
        scouting: [0.2474, 0.1342, -0.164],
    },
);

/// How many minutes of game time `frame` is into a game, at the fastest speed, which
/// ShieldBattery's games are played at.
pub fn minutes(frame: u32) -> f32 {
    frame as f32 * FRAME_DELAY_MS[FASTEST_SPEED_INDEX as usize] as f32 / 60_000.0
}

/// The frame `minutes` into a game falls on, to the nearest, at the fastest speed: [`minutes`]'s
/// inverse.
fn frame_at(minutes: f32) -> u32 {
    (minutes * 60_000.0 / FRAME_DELAY_MS[FASTEST_SPEED_INDEX as usize] as f32).round() as u32
}

/// The last frame a game's structures are logged through for its openings ([`opening_value`]):
/// five minutes, as late as any matchup's reading begins (a test holds every one to it).
pub const OPENING_LOG_FRAMES: u32 = 7200;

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
    pub recent: Recent,
    pub armies: Armies,
    /// What their opening is worth ([`opening_value`]).
    pub opening: f32,
    /// The share, from 0 to 1, of the other player's standing structures they have had in sight at
    /// some sample, by count: all of them while the other player has none standing, as after losing
    /// or leaving everything, which the games the weights are fitted on leave out.
    pub scouted: f32,
}

impl Side {
    /// Their army supply of one of [`WEIGHED_TYPES`], in the supply the game shows; nothing for any
    /// other type.
    fn type_supply(&self, unit_id: u16) -> f32 {
        WEIGHED_TYPES
            .iter()
            .position(|&id| id == unit_id)
            .map_or(0.0, |i| f32::from(self.armies.types[i]) / 2.0)
    }

    fn near_bases(&self) -> f32 {
        self.armies.near_bases as f32 / 2.0
    }

    fn threat(&self) -> f32 {
        self.armies.threat as f32 / 2.0
    }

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
    fn log_odds(
        &self,
        minutes: f32,
        reads_from: f32,
        way: f32,
        player: &Side,
        opponent: &Side,
    ) -> f32 {
        let at =
            |weights: &[f32; COUNT_MINUTES.len()]| at_minutes(&COUNT_MINUTES, weights, minutes);
        let opening = |[start, later]: [f32; 2]| {
            at_minutes(
                &[reads_from, reads_from + 2.0, OPENING_GONE],
                &[start, later, 0.0],
                minutes,
            )
        };
        let scouting = |&[start, first, second]: &[f32; SCOUTING_FADE.len()]| {
            let [first_at, second_at, gone] = SCOUTING_FADE;
            at_minutes(
                &[reads_from, first_at, second_at, gone],
                &[start, first, second, 0.0],
                minutes,
            )
        };
        match self {
            Counts::Gaps {
                army,
                recent_mined,
                recent_lost,
                types,
                near_bases,
                threat,
                opening: opening_weights,
                scouting: scouting_weights,
            } => {
                let (mine, theirs) = (player.recent, opponent.recent);
                let types: f32 = types
                    .iter()
                    .map(|(id, weights)| {
                        at(weights) * (player.type_supply(*id) - opponent.type_supply(*id))
                    })
                    .sum();
                at(army) * amounts_gap(player.army_supply, opponent.army_supply)
                    + at(recent_mined) * amounts_gap(mine.mined, theirs.mined)
                    + at(recent_lost) * amounts_gap(mine.lost, theirs.lost)
                    + types
                    + at(near_bases) * (player.near_bases() - opponent.near_bases())
                    + at(threat) * (player.threat() - opponent.threat())
                    + opening(*opening_weights) * (player.opening - opponent.opening)
                    + scouting(scouting_weights) * (player.scouted - opponent.scouted)
            }
            Counts::EachSide([first_weights, second_weights]) => {
                let (first, second) = match way > 0.0 {
                    true => (player, opponent),
                    false => (opponent, player),
                };
                way * (first_weights.log_odds(first, at, opening, scouting)
                    - second_weights.log_odds(second, at, opening, scouting))
            }
        }
    }
}

/// The gap between two amounts, scaled by the square root of their sum, counted as at least one.
fn scaled_gap(mine: f32, theirs: f32) -> f32 {
    (mine - theirs) / (mine + theirs).max(1.0).powf(SIZE_POWER)
}

/// [`scaled_gap`] for two amounts either of which can fall below zero, as a recent loss can where a
/// side gained more than it mined, by the sum of their sizes.
fn amounts_gap(mine: f32, theirs: f32) -> f32 {
    (mine - theirs) / (mine.abs() + theirs.abs()).max(1.0).powf(SIZE_POWER)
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
            + curve
                .counts
                .log_odds(minutes, curve.reads_from, way, &player, &opponent),
    )
}

/// What the opening of a player of `race` facing one of `opponent` is worth, from the structures
/// they started (`started`, in the order seen) by the frame their matchup's reading begins, their
/// start at tile `own` and their opponent's at `theirs` ([`opening::OpeningTree`]). `None` while
/// either race is still a random pick.
pub fn opening_value(
    race: RaceView,
    opponent: RaceView,
    started: &[Started],
    own: (i32, i32),
    theirs: (i32, i32),
) -> Option<f32> {
    let (curve, _) = matchup(race, opponent)?;
    let cut = frame_at(curve.reads_from);
    Some(opening::tree(race, opponent)?.value(started, own, theirs, cut))
}

/// The least one more base counts for in log odds when a lead is read in bases ([`lead_in_bases`]):
/// about the hundredth smallest of a thousand late in a game, as a trailing protoss's can fall
/// below against a zerg, where its workers weigh against it nearly as much as its money and
/// minerals weigh for it.
const BASE_WORTH_LEAST: f32 = 0.25;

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
/// of their own, so two players alike but for one base are a base apart exactly. A base counts for
/// at least [`BASE_WORTH_LEAST`], so a game late enough that one adds next to nothing for the
/// trailing player does not read as a lead of dozens of bases. `None` where [`log_odds`] reads
/// nothing.
pub fn lead_in_bases(minutes: f32, first: Side, second: Side) -> Option<f32> {
    let lead = log_odds(minutes, first, second)?;
    let (trailing, leading) = match lead >= 0.0 {
        true => (second, first),
        false => (first, second),
    };
    // A player's log odds are the other's negated, so the trailing player's stand at -|lead|.
    let base = log_odds(minutes, with_base(trailing)?, leading)? + lead.abs();
    Some(lead / base.max(BASE_WORTH_LEAST))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RACES: [RaceView; 3] = [RaceView::Zerg, RaceView::Terran, RaceView::Protoss];
    /// Every matchup's curve.
    const CURVES: [&MatchupCurve; 6] = [
        &ZERG_TERRAN,
        &ZERG_PROTOSS,
        &PROTOSS_TERRAN,
        &TERRAN_TERRAN,
        &PROTOSS_PROTOSS,
        &ZERG_ZERG,
    ];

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
            recent: Recent::default(),
            armies: Armies::default(),
            opening: 0.0,
            scouted: 0.0,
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

    /// `side`, having mined `mined` and lost `lost` lately.
    fn recently(side: Side, mined: f32, lost: f32) -> Side {
        Side {
            recent: Recent { mined, lost },
            ..side
        }
    }

    /// `side`, having had `share` of the other side's standing structures in sight.
    fn scouted(side: Side, share: f32) -> Side {
        Side {
            scouted: share,
            ..side
        }
    }

    #[test]
    fn a_base_counts_for_at_least_its_least_worth_however_late() {
        // Late between a zerg and a protoss, on big scores with plenty left to mine and many
        // workers, one more base for a trailing protoss adds little: its workers weigh against it
        // as much as its money and minerals weigh for it.
        let zerg = Side {
            minerals_left: 70_000.0,
            workers: 75,
            ..side(RaceView::Zerg, 41_000.0)
        };
        let protoss = Side {
            minerals_left: 70_000.0,
            workers: 75,
            ..side(RaceView::Protoss, 40_000.0)
        };
        let lead = log_odds(20.0, zerg, protoss).unwrap();
        assert!(lead > 0.0, "{lead}");
        let worth = log_odds(20.0, with_base(protoss).unwrap(), zerg).unwrap() + lead;
        assert!(worth < BASE_WORTH_LEAST, "{worth}");
        let bases = lead_in_bases(20.0, zerg, protoss).unwrap();
        assert!(close(bases, lead / BASE_WORTH_LEAST), "{bases}");
        assert!(close(lead_in_bases(20.0, protoss, zerg).unwrap(), -bases));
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
            recent: Recent::default(),
            armies: Armies::default(),
            opening: 0.0,
            scouted: 0.0,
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
        // On equal scores, with the workers, army supply, recent mining and losses and share of
        // the other side's structures seen that these games have on average at six minutes and at
        // sixteen.
        let six = win_chance(
            6.0,
            scouted(
                recently(side_with(RaceView::Zerg, 4700.0, 21, 7.0), 1480.0, 90.0),
                0.31,
            ),
            scouted(
                recently(side_with(RaceView::Terran, 4700.0, 28, 10.0), 1520.0, 85.0),
                0.69,
            ),
        );
        let sixteen = win_chance(
            16.0,
            scouted(
                recently(
                    side_with(RaceView::Zerg, 15_800.0, 42, 46.0),
                    3090.0,
                    1680.0,
                ),
                0.45,
            ),
            scouted(
                recently(
                    side_with(RaceView::Terran, 15_800.0, 48, 62.0),
                    2770.0,
                    1280.0,
                ),
                0.73,
            ),
        );
        assert!(six.unwrap() < 0.5, "{six:?}");
        assert!(sixteen.unwrap() > 0.5, "{sixteen:?}");
    }

    const ZERGLING: u16 = 37;
    const MARINE: u16 = 0;
    const SCV: u16 = 7;
    const BUNKER: u16 = 125;
    const COMMAND_CENTER: u16 = 106;
    const EGG: u16 = 36;

    /// A finished unit of `player`'s on the ground at `tile`, taking `supply` halves.
    fn piece(player: u8, unit_id: u16, tile: (i32, i32), supply: u32) -> Piece {
        Piece {
            player,
            unit_id,
            completed: true,
            airborne: false,
            tile,
            supply,
        }
    }

    #[test]
    fn an_army_is_near_a_base_within_twelve_tiles_of_another_players_hall_on_the_ground() {
        let pieces = [
            piece(1, COMMAND_CENTER, (50, 50), 0),
            // Twelve tiles off along a diagonal is 12.04 tiles: not near.
            piece(0, ZERGLING, (59, 58), 1),
            piece(0, ZERGLING, (62, 50), 1),
            piece(0, ZERGLING, (50, 38), 1),
            piece(0, ZERGLING, (63, 50), 1),
            // A player's own hall is no base to be near.
            piece(1, MARINE, (50, 51), 2),
        ];
        let [zerg, terran] = armies::<2>(&pieces);
        assert_eq!(zerg.near_bases, 2);
        assert_eq!(terran.near_bases, 0);
        let lifted = [
            Piece {
                airborne: true,
                ..pieces[0]
            },
            pieces[2],
        ];
        assert_eq!(armies::<2>(&lifted)[0].near_bases, 0);
    }

    #[test]
    fn an_army_among_another_players_workers_is_a_threat_less_what_defends_them() {
        let mut pieces = vec![
            piece(1, SCV, (20, 20), 2),
            // Sixteen halves of zerglings within ten tiles of the SCV, two more past it.
            piece(0, ZERGLING, (28, 26), 16),
            piece(0, ZERGLING, (31, 20), 2),
        ];
        assert_eq!(armies::<2>(&pieces)[0].threat, 16);
        // A marine there takes its two halves off, a bunker there eight.
        pieces.push(piece(1, MARINE, (25, 20), 2));
        pieces.push(piece(1, BUNKER, (20, 29), 0));
        assert_eq!(armies::<2>(&pieces)[0].threat, 6);
        // An unfinished bunker defends nothing; more defense than army leaves no threat.
        pieces.push(Piece {
            completed: false,
            ..piece(1, BUNKER, (21, 21), 0)
        });
        pieces.push(piece(1, MARINE, (19, 20), 8));
        assert_eq!(armies::<2>(&pieces)[0].threat, 0);
        // The workers' side threatens nothing of its own: the zerg has no workers.
        assert_eq!(armies::<2>(&pieces)[1].threat, 0);
    }

    #[test]
    fn an_army_type_counts_finished_units_that_are_no_worker_egg_or_building() {
        let zergling = WEIGHED_TYPES
            .iter()
            .position(|&id| id == ZERGLING)
            .expect("some matchup weighs zerglings");
        let pieces = [
            piece(0, ZERGLING, (0, 0), 1),
            piece(0, ZERGLING, (90, 90), 1),
            Piece {
                completed: false,
                ..piece(0, ZERGLING, (0, 0), 1)
            },
            piece(0, EGG, (0, 0), 2),
            piece(1, ZERGLING, (0, 0), 1),
        ];
        let [mine, theirs] = armies::<2>(&pieces);
        assert_eq!(mine.types[zergling], 2);
        assert_eq!(mine.types.iter().sum::<u16>(), 2);
        assert_eq!(theirs.types[zergling], 1);
    }

    #[test]
    fn every_type_a_curve_weighs_is_one_the_armies_count() {
        for curve in CURVES {
            let weighed: Vec<u16> = match &curve.counts {
                Counts::EachSide([first, second]) => first
                    .types
                    .iter()
                    .chain(second.types)
                    .map(|t| t.0)
                    .collect(),
                Counts::Gaps { types, .. } => types.iter().map(|t| t.0).collect(),
            };
            assert!(!weighed.is_empty());
            assert!(
                weighed.iter().all(|id| WEIGHED_TYPES.contains(id)),
                "{weighed:?}"
            );
        }
    }

    #[test]
    fn between_two_races_army_types_bases_and_threat_carry_each_sides_own_weights() {
        let Counts::EachSide([first, second]) = &ZERG_TERRAN.counts else {
            panic!("zerg against terran weighs each side's counts");
        };
        let mut zerg_armies = Armies {
            near_bases: 20,
            threat: 12,
            ..Armies::default()
        };
        let mut terran_armies = Armies {
            near_bases: 6,
            ..Armies::default()
        };
        for (armies, weighed, halves) in [
            (&mut zerg_armies, first.types, 10),
            (&mut terran_armies, second.types, 14),
        ] {
            for (id, _) in weighed.iter() {
                let i = WEIGHED_TYPES.iter().position(|w| w == id).unwrap();
                armies.types[i] = halves;
            }
        }
        let zerg = Side {
            armies: zerg_armies,
            ..side(RaceView::Zerg, 9000.0)
        };
        let terran = Side {
            armies: terran_armies,
            ..side(RaceView::Terran, 9000.0)
        };
        // Thirteen minutes is one of the curve's minutes and one of the counts', third of four.
        let log_odds = ZERG_TERRAN.offset[7]
            + first.types.iter().map(|(_, w)| w[2] * 5.0).sum::<f32>()
            - second.types.iter().map(|(_, w)| w[2] * 7.0).sum::<f32>()
            + first.near_bases[2] * 10.0
            - second.near_bases[2] * 3.0
            + first.threat[2] * 6.0
            - second.threat[2] * 0.0;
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
    fn in_a_mirror_army_types_bases_and_threat_count_by_their_plain_gaps() {
        let Counts::Gaps {
            types,
            near_bases,
            threat,
            ..
        } = &ZERG_ZERG.counts
        else {
            panic!("a zerg mirror weighs the gaps between the sides");
        };
        let (id, _) = types[0];
        let i = WEIGHED_TYPES.iter().position(|&w| w == id).unwrap();
        let mut first = Armies {
            near_bases: 12,
            threat: 4,
            ..Armies::default()
        };
        first.types[i] = 30;
        let mut second = Armies {
            near_bases: 2,
            ..Armies::default()
        };
        second.types[i] = 10;
        let alike = side(RaceView::Zerg, 9000.0);
        let log_odds = types[0].1[2] * (15.0 - 5.0) + near_bases[2] * (6.0 - 1.0) + threat[2] * 2.0;
        let chance = win_chance(
            13.0,
            Side {
                armies: first,
                ..alike
            },
            Side {
                armies: second,
                ..alike
            },
        )
        .unwrap();
        let expected = 1.0 / (1.0 + (-log_odds).exp());
        assert!(close(chance, expected), "{chance} against {expected}");
    }

    #[test]
    fn an_opening_counts_from_the_reading_s_start_and_for_nothing_from_ten_minutes() {
        let Counts::EachSide([first, second]) = &ZERG_TERRAN.counts else {
            panic!("zerg against terran weighs each side's counts");
        };
        let (zerg, terran) = (
            Side {
                opening: 0.4,
                ..side(RaceView::Zerg, 4000.0)
            },
            Side {
                opening: -0.2,
                ..side(RaceView::Terran, 4000.0)
            },
        );
        let alike = (side(RaceView::Zerg, 4000.0), side(RaceView::Terran, 4000.0));
        let change = |minutes: f32| {
            let with = log_odds(minutes, zerg, terran).unwrap();
            let without = log_odds(minutes, alike.0, alike.1).unwrap();
            with - without
        };
        assert!(close(
            change(4.0),
            first.opening[0] * 0.4 + second.opening[0] * 0.2
        ));
        assert!(close(
            change(6.0),
            first.opening[1] * 0.4 + second.opening[1] * 0.2
        ));
        // Halfway from six minutes to ten, half of six minutes' weight.
        assert!(close(
            change(8.0),
            (first.opening[1] * 0.4 + second.opening[1] * 0.2) / 2.0
        ));
        assert_eq!(change(10.0), 0.0);
        assert_eq!(change(15.0), 0.0);
    }

    #[test]
    fn scouting_counts_from_the_reading_s_start_and_for_nothing_from_its_last_fade_minute() {
        let Counts::EachSide([first, second]) = &ZERG_TERRAN.counts else {
            panic!("zerg against terran weighs each side's counts");
        };
        let (zerg, terran) = (side(RaceView::Zerg, 4000.0), side(RaceView::Terran, 4000.0));
        let change = |minutes: f32| {
            log_odds(minutes, scouted(zerg, 0.6), scouted(terran, 0.2)).unwrap()
                - log_odds(minutes, zerg, terran).unwrap()
        };
        let (z, t) = (first.scouting, second.scouting);
        assert!(close(change(4.0), z[0] * 0.6 - t[0] * 0.2));
        assert!(close(change(SCOUTING_FADE[0]), z[1] * 0.6 - t[1] * 0.2));
        // Halfway between two of the minutes it is weighed at, halfway between their weights.
        let halfway = (SCOUTING_FADE[0] + SCOUTING_FADE[1]) / 2.0;
        assert!(close(
            change(halfway),
            (z[1] + z[2]) / 2.0 * 0.6 - (t[1] + t[2]) / 2.0 * 0.2
        ));
        let gone = SCOUTING_FADE[SCOUTING_FADE.len() - 1];
        assert_eq!(change(gone), 0.0);
        assert_eq!(change(gone + 5.0), 0.0);

        // Between two of one race, by the gap.
        let Counts::Gaps { scouting, .. } = &ZERG_ZERG.counts else {
            panic!("a mirror weighs the gaps");
        };
        let (one, other) = (side(RaceView::Zerg, 4000.0), side(RaceView::Zerg, 4000.0));
        let mirrored = log_odds(4.0, scouted(one, 0.6), scouted(other, 0.2)).unwrap()
            - log_odds(4.0, one, other).unwrap();
        assert!(close(mirrored, scouting[0] * 0.4));
    }

    #[test]
    fn an_opening_is_read_from_what_was_started_by_the_reading_s_start() {
        let own = (10, 10);
        let theirs = (100, 100);
        // A Barracks at 1:01, then a Factory: at 2:30, and at 4:01, after the reading begins.
        let rax = Started {
            frame: 1464,
            unit_id: 111,
            tile: (12, 14),
        };
        let early = [
            rax,
            Started {
                frame: 3576,
                unit_id: 113,
                ..rax
            },
        ];
        let late = [
            rax,
            Started {
                frame: 5736,
                unit_id: 113,
                ..rax
            },
        ];
        let value = |started: &[Started]| {
            opening_value(RaceView::Terran, RaceView::Zerg, started, own, theirs).unwrap()
        };
        let tree = opening::tree(RaceView::Terran, RaceView::Zerg).unwrap();
        assert_eq!(value(&late), tree.value(&late[..1], own, theirs, 5714));
        assert_eq!(value(&early), tree.value(&early, own, theirs, 5714));
        assert_eq!(
            opening_value(RaceView::Random, RaceView::Zerg, &early, own, theirs),
            None
        );
    }

    #[test]
    fn every_matchups_reading_begins_by_the_last_frame_an_opening_is_logged_through() {
        for curve in CURVES {
            assert!(
                frame_at(curve.reads_from) <= OPENING_LOG_FRAMES,
                "{}",
                curve.reads_from
            );
        }
        assert_eq!(frame_at(4.0), 5714);
        assert_eq!(frame_at(5.0), 7143);
    }

    #[test]
    fn between_terrans_an_opening_counts_for_nothing() {
        let Counts::Gaps { opening, .. } = &TERRAN_TERRAN.counts else {
            panic!("a terran mirror weighs the gaps between the sides");
        };
        assert_eq!(*opening, [0.0, 0.0]);
    }

    #[test]
    fn recent_sums_halve_every_minute_and_count_what_was_mined_and_not_kept_as_lost() {
        // Over a minute, what came in is spread evenly over it: on average worth the mean of
        // 0.5^age over ages from 0 to 1, 0.5 / ln 2.
        let spread = 0.5 / std::f32::consts::LN_2;
        let recent = Recent {
            mined: 800.0,
            lost: 200.0,
        }
        .after(1.0, 300.0, 250.0);
        assert!(close(recent.mined, 400.0 + 300.0 * spread), "{recent:?}");
        assert!(close(recent.lost, 100.0 + 50.0 * spread), "{recent:?}");
        // A thousand a minute, all kept, settles at a thousand over ln 2, about a minute and a half
        // of it, however finely it is sampled.
        let settled = 1000.0 / std::f32::consts::LN_2;
        for (steps, minutes) in [(600, 0.1), (60, 1.0), (6, 10.0)] {
            let steady = (0..steps).fold(Recent::default(), |recent, _| {
                recent.after(minutes, 1000.0 * minutes, 1000.0 * minutes)
            });
            assert!(
                (steady.mined - settled).abs() < 0.5,
                "every {minutes} minutes: {steady:?} against {settled}"
            );
            assert!(steady.lost.abs() < 1e-2, "{steady:?}");
        }
    }

    #[test]
    fn a_step_of_no_time_counts_what_came_in_whole() {
        let recent = Recent {
            mined: 800.0,
            lost: 200.0,
        }
        .after(0.0, 30.0, 10.0);
        assert_eq!(
            recent,
            Recent {
                mined: 830.0,
                lost: 220.0
            }
        );
    }

    #[test]
    fn a_gap_that_can_fall_below_zero_is_scaled_by_both_sizes() {
        assert!(close(amounts_gap(-100.0, 300.0), -20.0));
        assert!(close(amounts_gap(300.0, -100.0), 20.0));
        // Two amounts at or above zero are scaled as two scores are.
        assert!(close(amounts_gap(900.0, 700.0), scaled_gap(900.0, 700.0)));
        assert!(close(amounts_gap(0.25, 0.0), 0.25));
    }

    #[test]
    fn in_a_mirror_the_gaps_in_recent_mining_and_losses_carry_their_own_weights() {
        for (race, curve) in [
            (RaceView::Zerg, &ZERG_ZERG),
            (RaceView::Terran, &TERRAN_TERRAN),
            (RaceView::Protoss, &PROTOSS_PROTOSS),
        ] {
            let Counts::Gaps {
                recent_mined,
                recent_lost,
                ..
            } = &curve.counts
            else {
                panic!("a {race:?} mirror weighs the gaps between the sides");
            };
            let alike = side_with(race, 9000.0, 40, 50.0);
            let (first, second) = (
                Side {
                    recent: Recent {
                        mined: 1500.0,
                        lost: 300.0,
                    },
                    ..alike
                },
                Side {
                    recent: Recent {
                        mined: 1000.0,
                        lost: -50.0,
                    },
                    ..alike
                },
            );
            // Thirteen minutes is one of the curve's minutes and one of the counts', third of four.
            let log_odds = recent_mined[2] * amounts_gap(1500.0, 1000.0)
                + recent_lost[2] * amounts_gap(300.0, -50.0);
            let chance = win_chance(13.0, first, second).unwrap();
            let expected = 1.0 / (1.0 + (-log_odds).exp());
            assert!(
                close(chance, expected),
                "{race:?}: {chance} against {expected}"
            );
        }
    }

    #[test]
    fn between_two_races_each_sides_workers_and_army_carry_their_own_weights() {
        let Counts::EachSide([first, second]) = &ZERG_TERRAN.counts else {
            panic!("zerg against terran weighs each side's counts");
        };
        // Thirteen minutes is one of the curve's minutes and one of the counts', third of four.
        let (zerg, terran) = (
            side_with(RaceView::Zerg, 9000.0, 38, 37.5),
            side_with(RaceView::Terran, 9000.0, 45, 47.5),
        );
        let log_odds = ZERG_TERRAN.offset[7] + first.workers[2] * 38.0 - second.workers[2] * 45.0
            + first.army[2] * 37.5
            - second.army[2] * 47.5;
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
    fn between_two_races_each_sides_recent_mining_and_losses_carry_their_own_weights() {
        let Counts::EachSide([first, second]) = &PROTOSS_TERRAN.counts else {
            panic!("protoss against terran weighs each side's counts");
        };
        let protoss = Side {
            recent: Recent {
                mined: 1800.0,
                lost: 600.0,
            },
            ..side(RaceView::Protoss, 7000.0)
        };
        let terran = Side {
            recent: Recent {
                mined: 1400.0,
                lost: 250.0,
            },
            ..side(RaceView::Terran, 7000.0)
        };
        // Eight minutes is one of the curve's minutes and one of the counts', second of four.
        let log_odds = PROTOSS_TERRAN.offset[5] + first.recent_mined[1] * 1800.0
            - second.recent_mined[1] * 1400.0
            + first.recent_lost[1] * 600.0
            - second.recent_lost[1] * 250.0;
        let chance = win_chance(8.0, protoss, terran).unwrap();
        let expected = 1.0 / (1.0 + (-log_odds).exp());
        assert!(close(chance, expected), "{chance} against {expected}");
        let terrans = win_chance(8.0, terran, protoss).unwrap();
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
