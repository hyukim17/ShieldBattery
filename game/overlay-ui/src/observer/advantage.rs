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
//! last minute or two, each counted in full as it happens and at half its worth a minute later (see
//! [`Recent`]), since a side that is bleeding or mining hard is on its way somewhere its score does
//! not show yet: in every matchup a side's recent losses count against it, and its recent mining
//! for it but between terrans from eight minutes to thirteen, where it counts for next to nothing.
//! And so does what each side's army is and where it stands ([`Armies`]): its supply of each army
//! type its matchup weighs, which says what the army is good against beyond what it cost; its army
//! within twelve tiles of the other side's town halls; and its army among the other side's workers,
//! within ten tiles of any of them, less what defends them there, the other side's army and four
//! supply for each finished Bunker, Sunken Colony or Photon Cannon, which is the threat of losing
//! the workers before any of them is lost. A unit loaded in a transport or bunker counts where that
//! is; a hallucination counts for nothing.
//! Between two players of one race, the one with more army supply on the same score is
//! ahead: between protoss and between zergs most around thirteen minutes, between terrans around
//! eight minutes and twenty but hardly at thirteen. Between two races, each
//! side's workers and army supply carry weights of their own: against a zerg, a terran whose same
//! score is more army is the better placed, and after eight minutes one whose score is more workers
//! the worse.
//!
//! Every constant here is a logistic fit of who won against these readings, taken from
//! ShieldBattery's one-on-one games at every minute from two to twenty. A chance assumes good play,
//! the way a position is judged on the moves a strong player would make: each curve's steepness and
//! offset are fitted as moving with the two players' rating and read as for two players rated 1830,
//! the average of games between players rated 1750 or more, who turn a lead into a win more surely
//! than most. A steepness or offset that would change sign on the way to that rating stops at zero,
//! and every other weight (workers, army, recent mining and losses, army types, army near bases,
//! threat and minerals left) is the same at every rating. Nothing here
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
const FIRST_BUILDING: u16 = 106;

/// Command Center, Hatchery, Lair, Hive and Nexus.
const TOWN_HALLS: [u16; 5] = [106, 131, 132, 133, 154];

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

/// What a side has mined and lost lately, in minerals with gas at half: each amount counted in full
/// when it is mined or lost and halving in worth every [`RECENT_HALF_LIFE`] minutes after, so a
/// steady income settles at about one and a half minutes of it.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Recent {
    pub mined: f32,
    /// What was mined and not kept, as owned or banked: everything that died, at what it cost.
    pub lost: f32,
}

impl Recent {
    /// These sums `minutes` later, through which `mined` more was mined and what is owned and
    /// banked grew by `kept`.
    pub fn after(self, minutes: f32, mined: f32, kept: f32) -> Recent {
        let worth = 0.5f32.powf(minutes / RECENT_HALF_LIFE);
        Recent {
            mined: self.mined * worth + mined,
            lost: self.lost * worth + mined - kept,
        }
    }
}

/// What the makeup of each side and its recent mining and losses add to a matchup's curve, beyond
/// the cost its score already counts, by weights given at each of [`COUNT_MINUTES`].
enum Counts {
    /// Between two races: each side's workers, army supply, recent mining and recent losses, each
    /// with a weight of its own, the second race's taken from the first's log odds.
    EachSide {
        first_workers: [f32; COUNT_MINUTES.len()],
        second_workers: [f32; COUNT_MINUTES.len()],
        first_army: [f32; COUNT_MINUTES.len()],
        second_army: [f32; COUNT_MINUTES.len()],
        first_recent_mined: [f32; COUNT_MINUTES.len()],
        second_recent_mined: [f32; COUNT_MINUTES.len()],
        first_recent_lost: [f32; COUNT_MINUTES.len()],
        second_recent_lost: [f32; COUNT_MINUTES.len()],
        /// Weights on the supply of each army type named, the others weighing nothing.
        first_types: &'static [(u16, [f32; COUNT_MINUTES.len()])],
        second_types: &'static [(u16, [f32; COUNT_MINUTES.len()])],
        first_near_bases: [f32; COUNT_MINUTES.len()],
        second_near_bases: [f32; COUNT_MINUTES.len()],
        first_threat: [f32; COUNT_MINUTES.len()],
        second_threat: [f32; COUNT_MINUTES.len()],
    },
    /// Between two of one race: the gaps in army supply, recent mining and recent losses, each
    /// scaled the way the scores' gap is ([`amounts_gap`]), and the plain gaps in each army type's
    /// supply, the army near bases and the threat.
    Gaps {
        army: [f32; COUNT_MINUTES.len()],
        recent_mined: [f32; COUNT_MINUTES.len()],
        recent_lost: [f32; COUNT_MINUTES.len()],
        types: &'static [(u16, [f32; COUNT_MINUTES.len()])],
        near_bases: [f32; COUNT_MINUTES.len()],
        threat: [f32; COUNT_MINUTES.len()],
    },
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
    minerals_left: 0.00447,
    ..curve(
        [
            0.0000, 0.1234, 0.1530, 0.2027, 0.1768, 0.1974, 0.1567, 0.1447, 0.1372, 0.1331,
        ],
        [
            0.216, 0.209, 0.108, 0.289, 0.290, 0.407, -0.839, -1.879, -1.155, -0.702,
        ],
        Counts::EachSide {
            first_workers: [-0.02385, 0.008021, 0.009696, 0.01112],
            second_workers: [0.03213, -0.0197, -0.0262, -0.01159],
            first_army: [0.02546, 0.02503, 0.01025, 0.004255],
            second_army: [0.02083, 0.01919, 0.01581, 0.02209],
            first_recent_mined: [0.001754, 0.000462, 0.0005469, 0.0007922],
            second_recent_mined: [0.001287, 0.001013, 0.000444, 0.0003784],
            first_recent_lost: [-0.001561, -0.000491, -0.0003927, -0.0005192],
            second_recent_lost: [-0.002504, -0.0005326, -0.0005922, -0.0004368],
            first_types: &[
                (37, [-0.005836, -0.01139, 0.006685, 0.001778]),
                (43, [-0.02903, -0.0299, -0.02594, -0.0007668]),
                (38, [0.01597, -0.004257, -0.01115, -0.006771]),
                (103, [0.01886, 0.01576, -0.002673, -0.007505]),
                (47, [2.352e-05, 0.006469, 0.001223, -0.006386]),
                (46, [0.0, 0.006099, 0.04052, 0.0001727]),
                (39, [0.0, 0.01953, 0.009743, 0.0006473]),
            ],
            second_types: &[
                (0, [0.004729, 0.01374, -0.0107, -0.00724]),
                (34, [0.01668, 0.02732, -0.0003076, -0.007492]),
                (9, [-0.0001612, 0.009203, 0.03695, 0.0004548]),
                (5, [-0.001256, -0.001417, 0.01332, 0.009376]),
                (2, [-0.01453, 0.0002385, 0.002752, -0.00824]),
                (32, [-0.0007715, -0.004831, -0.02341, -0.02023]),
                (30, [0.0005779, 0.00454, 0.003721, 0.003934]),
                (3, [0.005569, -0.005198, -0.006374, 0.01984]),
                (11, [0.000344, 0.008887, 0.01021, -0.01254]),
                (58, [-0.001307, -0.01611, -0.02236, 0.002365]),
                (8, [-0.009871, -0.03623, -0.007123, 0.003379]),
            ],
            first_near_bases: [0.07372, 0.0003864, 0.0196, 0.01554],
            second_near_bases: [0.1028, 0.00411, 0.03623, -0.004059],
            first_threat: [0.2003, 0.01721, 0.005639, 0.02742],
            second_threat: [0.09065, 0.05524, -0.03776, 0.08453],
        },
    )
};

const ZERG_PROTOSS: MatchupCurve = MatchupCurve {
    minerals_left: 0.00518,
    ..curve(
        [
            0.0066, 0.1188, 0.1964, 0.1958, 0.1861, 0.1965, 0.1619, 0.1356, 0.1251, 0.0895,
        ],
        [
            0.612, 0.864, 1.212, 1.465, 1.452, 1.477, 0.639, -0.278, 0.219, -0.311,
        ],
        Counts::EachSide {
            first_workers: [0.02786, 0.009604, -0.007892, -0.01459],
            second_workers: [0.05852, -0.01625, -0.03158, -0.03426],
            first_army: [0.07594, -0.002363, 0.006551, 0.00778],
            second_army: [-0.0294, 0.03059, 0.01463, 0.002577],
            first_recent_mined: [0.001714, 0.0007944, 0.0005869, 0.0004],
            second_recent_mined: [0.001807, 0.001118, 0.0006539, 0.0006837],
            first_recent_lost: [-0.001363, -0.0005087, -0.0002276, -0.0003625],
            second_recent_lost: [-0.001693, -0.0003508, -0.000375, -0.0005643],
            first_types: &[
                (37, [0.008318, 0.01373, 0.01795, 0.005805]),
                (38, [-0.01105, -0.004313, -0.009273, -0.01263]),
                (47, [-0.001311, -0.009478, -0.0009647, 0.009086]),
                (103, [0.00189, 0.01104, -0.007718, -0.0083]),
                (43, [0.002103, -0.009889, -0.02457, -0.0205]),
            ],
            second_types: &[
                (65, [0.008518, -0.01089, -0.01453, 0.0004719]),
                (60, [-0.00311, -0.01712, -0.02359, 0.005115]),
                (67, [0.0002929, 0.02202, 0.03979, 0.004323]),
                (66, [-0.006802, -0.0007862, 0.008875, 0.006101]),
                (84, [6.405e-06, 0.000914, -0.002351, -0.01113]),
                (61, [0.002155, 0.005568, 0.01034, 0.001337]),
                (68, [0.0004121, 0.01671, 0.008424, -0.009508]),
            ],
            first_near_bases: [0.1647, 0.03707, 0.02903, 0.03696],
            second_near_bases: [0.04318, 0.01344, 0.01069, 0.01448],
            first_threat: [0.06794, 0.3347, 0.01541, 0.39],
            second_threat: [0.02944, 0.02702, 0.01056, 0.01906],
        },
    )
};

const PROTOSS_TERRAN: MatchupCurve = MatchupCurve {
    minerals_left: 0.00421,
    ..curve(
        [
            0.1164, 0.1410, 0.2083, 0.1941, 0.1870, 0.1780, 0.1457, 0.1226, 0.1062, 0.1130,
        ],
        [
            -0.215, -0.170, -0.355, -0.410, -0.467, -1.023, -1.048, -1.072, -0.707, -1.126,
        ],
        Counts::EachSide {
            first_workers: [-0.007993, 0.022, -0.02525, -0.01033],
            second_workers: [0.02293, 0.005244, -0.02625, -0.01623],
            first_army: [0.005259, 0.01928, 0.01962, 0.02223],
            second_army: [0.0494, 0.01687, 0.002633, 0.003822],
            first_recent_mined: [0.0007888, 8.337e-05, 0.000506, 0.0006883],
            second_recent_mined: [0.0005458, 0.0003766, 0.0005388, 0.001026],
            first_recent_lost: [-0.0009456, -0.0005338, -0.0005951, -0.0003908],
            second_recent_lost: [-0.0005234, -0.0001832, -0.0005324, -0.0003956],
            first_types: &[
                (66, [-0.01159, -0.02114, -0.0236, -0.007022]),
                (84, [0.001874, 0.003316, 0.00524, 0.003402]),
                (65, [-0.01483, -0.01223, -0.02136, -0.0147]),
                (69, [0.004655, -0.01299, -0.06334, -0.04881]),
                (83, [0.003081, -0.02561, -0.04767, -0.02104]),
                (67, [-0.0004371, -0.006567, -0.03188, -0.02052]),
                (71, [0.0, 0.02376, 0.05469, 0.003235]),
                (61, [0.01552, 0.03409, -0.0003472, -0.002833]),
            ],
            second_types: &[
                (2, [0.005054, -0.001694, 0.005293, 0.00583]),
                (0, [-0.01298, -0.02232, -0.01593, -0.01341]),
                (5, [0.01321, 0.005179, 0.004222, 0.02618]),
                (30, [-0.002373, 0.008998, 0.006335, 0.01491]),
                (3, [-0.002422, 0.009393, 0.00533, -0.01002]),
                (9, [-2.687e-05, -0.0006158, -0.001439, 0.002509]),
                (11, [-0.0003553, -0.00675, -0.008507, -0.002043]),
            ],
            first_near_bases: [0.09484, 0.02029, 0.02488, 0.0155],
            second_near_bases: [0.1256, 0.01503, 0.02632, 0.01177],
            first_threat: [0.08821, 0.08635, 0.002332, 0.02825],
            second_threat: [0.09699, 0.0355, 0.03059, -0.1135],
        },
    )
};

const TERRAN_TERRAN: MatchupCurve = MatchupCurve {
    // A terran mirror's fourth minute sorts winners from losers worse than any other matchup's.
    reads_from: 5.0,
    minerals_left: 0.00632,
    ..curve(
        [
            0.0000, 0.1036, 0.1016, 0.1701, 0.1850, 0.1917, 0.1390, 0.1431, 0.1061, 0.0836,
        ],
        EVEN,
        Counts::Gaps {
            army: [0.02454, 0.1613, -0.02334, 0.1759],
            recent_mined: [0.07716, -0.003533, -0.00146, 0.0263],
            recent_lost: [-0.0216, -0.003735, -0.02124, -0.02466],
            types: &[
                (0, [-0.02136, -0.04887, -0.03828, -0.002149]),
                (2, [-0.003695, 0.001677, -0.001016, -0.01567]),
                (3, [-0.006771, 0.002605, 0.009647, -0.01452]),
                (5, [0.01542, 0.01947, 0.006717, 0.01361]),
                (8, [0.02584, -0.03437, 0.01253, -0.01107]),
                (11, [0.0001325, -0.008743, -0.04103, -0.01204]),
                (30, [0.004838, 0.01726, 0.0002294, 0.01058]),
            ],
            near_bases: [0.09028, -0.001558, 0.02513, 0.01835],
            threat: [0.0791, 0.02537, 0.007592, -0.006339],
        },
    )
};

const PROTOSS_PROTOSS: MatchupCurve = curve(
    [
        0.0537, 0.0807, 0.1399, 0.1652, 0.1984, 0.1970, 0.1718, 0.1512, 0.1145, 0.1798,
    ],
    EVEN,
    Counts::Gaps {
        army: [0.118, 0.3017, 0.3799, 0.2155],
        recent_mined: [0.02115, 0.01989, 0.02871, 0.04918],
        recent_lost: [-0.005737, -0.01854, -0.01944, -0.05182],
        types: &[
            (61, [0.02467, 0.037, 0.0005528, 0.0009428]),
            (65, [-0.00271, -0.03029, -0.0104, -0.007503]),
            (66, [-0.009106, -0.03159, -0.0157, -0.002703]),
            (67, [0.0004111, 0.0151, 0.03747, 5.985e-06]),
            (69, [0.005106, 0.003913, -0.02741, -0.01736]),
            (83, [0.01644, 0.0205, -0.01934, -0.02195]),
            (84, [0.001006, 0.005173, 0.001014, 0.01708]),
        ],
        near_bases: [0.0255, 0.02257, 0.007504, 0.01573],
        threat: [0.04399, 0.04798, 0.00838, -0.001997],
    },
);

const ZERG_ZERG: MatchupCurve = curve(
    [
        0.0000, 0.1155, 0.1826, 0.2053, 0.2558, 0.2100, 0.1691, 0.1525, 0.0768, 0.1467,
    ],
    EVEN,
    Counts::Gaps {
        army: [0.04275, 0.3011, 0.5183, 0.3651],
        recent_mined: [0.08955, 0.1205, 0.08813, 0.1424],
        recent_lost: [-0.07284, -0.05463, -0.0451, -0.05659],
        types: &[
            (37, [0.0268, -0.0146, -0.03288, -0.0159]),
            (43, [0.001556, 0.002073, -0.03244, -0.0233]),
            (47, [0.01029, 0.04518, 0.01163, 0.005472]),
        ],
        near_bases: [0.03361, 0.00732, 0.00492, 0.008621],
        threat: [0.2425, -0.02526, -0.01726, 0.04153],
    },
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
    pub recent: Recent,
    pub armies: Armies,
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
    fn log_odds(&self, minutes: f32, way: f32, player: &Side, opponent: &Side) -> f32 {
        let at =
            |weights: &[f32; COUNT_MINUTES.len()]| at_minutes(&COUNT_MINUTES, weights, minutes);
        match self {
            Counts::Gaps {
                army,
                recent_mined,
                recent_lost,
                types,
                near_bases,
                threat,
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
            }
            Counts::EachSide {
                first_workers,
                second_workers,
                first_army,
                second_army,
                first_recent_mined,
                second_recent_mined,
                first_recent_lost,
                second_recent_lost,
                first_types,
                second_types,
                first_near_bases,
                second_near_bases,
                first_threat,
                second_threat,
            } => {
                let (first, second) = match way > 0.0 {
                    true => (player, opponent),
                    false => (opponent, player),
                };
                let types = |weighed: &[(u16, [f32; COUNT_MINUTES.len()])], side: &Side| {
                    weighed
                        .iter()
                        .map(|(id, weights)| at(weights) * side.type_supply(*id))
                        .sum::<f32>()
                };
                way * (at(first_workers) * first.workers as f32
                    - at(second_workers) * second.workers as f32
                    + at(first_army) * first.army_supply
                    - at(second_army) * second.army_supply
                    + at(first_recent_mined) * first.recent.mined
                    - at(second_recent_mined) * second.recent.mined
                    + at(first_recent_lost) * first.recent.lost
                    - at(second_recent_lost) * second.recent.lost
                    + types(first_types, first)
                    - types(second_types, second)
                    + at(first_near_bases) * first.near_bases()
                    - at(second_near_bases) * second.near_bases()
                    + at(first_threat) * first.threat()
                    - at(second_threat) * second.threat())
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
            recent: Recent::default(),
            armies: Armies::default(),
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
        // On equal scores, with the workers, army supply and recent mining and losses these games
        // have on average at six minutes and at sixteen.
        let six = win_chance(
            6.0,
            recently(side_with(RaceView::Zerg, 4700.0, 21, 7.0), 1480.0, 90.0),
            recently(side_with(RaceView::Terran, 4700.0, 28, 10.0), 1520.0, 85.0),
        );
        let sixteen = win_chance(
            16.0,
            recently(
                side_with(RaceView::Zerg, 15_800.0, 42, 46.0),
                3090.0,
                1680.0,
            ),
            recently(
                side_with(RaceView::Terran, 15_800.0, 48, 62.0),
                2770.0,
                1280.0,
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
        for curve in [
            &ZERG_TERRAN,
            &ZERG_PROTOSS,
            &PROTOSS_TERRAN,
            &TERRAN_TERRAN,
            &PROTOSS_PROTOSS,
            &ZERG_ZERG,
        ] {
            let weighed: Vec<u16> = match &curve.counts {
                Counts::EachSide {
                    first_types,
                    second_types,
                    ..
                } => first_types
                    .iter()
                    .chain(*second_types)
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
        let Counts::EachSide {
            first_types,
            second_types,
            first_near_bases,
            second_near_bases,
            first_threat,
            second_threat,
            ..
        } = &ZERG_TERRAN.counts
        else {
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
            (&mut zerg_armies, first_types, 10),
            (&mut terran_armies, second_types, 14),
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
            + first_types.iter().map(|(_, w)| w[2] * 5.0).sum::<f32>()
            - second_types.iter().map(|(_, w)| w[2] * 7.0).sum::<f32>()
            + first_near_bases[2] * 10.0
            - second_near_bases[2] * 3.0
            + first_threat[2] * 6.0
            - second_threat[2] * 0.0;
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
    fn recent_sums_halve_every_minute_and_count_what_was_mined_and_not_kept_as_lost() {
        let recent = Recent {
            mined: 800.0,
            lost: 200.0,
        }
        .after(1.0, 300.0, 250.0);
        assert!(close(recent.mined, 700.0), "{recent:?}");
        assert!(close(recent.lost, 150.0), "{recent:?}");
        // A thousand a minute, mined in tenths of a minute and all kept, settles at the sum of a
        // tenth's worth over every age: 100 / (1 - 0.5^0.1), about a minute and a half of it.
        let steady = (0..600).fold(Recent::default(), |recent, _| {
            recent.after(0.1, 100.0, 100.0)
        });
        let settled = 100.0 / (1.0 - 0.5f32.powf(0.1));
        assert!(
            (steady.mined - settled).abs() < 0.5,
            "{steady:?} against {settled}"
        );
        assert!(steady.lost.abs() < 1e-3, "{steady:?}");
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
        let Counts::EachSide {
            first_workers,
            second_workers,
            first_army,
            second_army,
            ..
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
    fn between_two_races_each_sides_recent_mining_and_losses_carry_their_own_weights() {
        let Counts::EachSide {
            first_recent_mined,
            second_recent_mined,
            first_recent_lost,
            second_recent_lost,
            ..
        } = &PROTOSS_TERRAN.counts
        else {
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
        let log_odds = PROTOSS_TERRAN.offset[5] + first_recent_mined[1] * 1800.0
            - second_recent_mined[1] * 1400.0
            + first_recent_lost[1] * 600.0
            - second_recent_lost[1] * 250.0;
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
