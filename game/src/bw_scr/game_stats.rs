//! The running record of the game the observer panels report from.
//!
//! Everything the matchup bar shows is true of the frame it is drawn on, so it is read straight off
//! BW. The stats wings are not: an income is a rate, a graph is a history, and a timeline is a list
//! of the moments something changed. None of that exists anywhere in the game's memory, so it is
//! built here, one sample per second of game time, from the counts and score tables BW does keep:
//! [`snapshot`] copies a frame out of the game, and [`GameStats::apply`] turns the copies into
//! history.
//!
//! This runs on BW's own thread, inside the step that advances the simulation, so it sees every
//! frame the simulation does, including the ones a replay seek fast-forwards through with nothing
//! drawn. Samples are taken on a fixed grid of frames, so every pass over the same stretch of game
//! samples the same frames, and the history is kept by frame and read as of the frame on screen.
//! That is what lets a replay seek without the history going wrong: a seek restores a keyframe of
//! a stretch already simulated, before or after the frame it left, and a replay simulates every
//! frame the same way every time, so whatever is already recorded for that stretch stays true.
//! Only a rollback re-simulates a frame that can come out differently, and it says so (see
//! [`Resimulation`]).
//!
//! The memory is bounded: [`MAX_SAMPLES`] rows of samples, past which the older half of the game
//! is kept at half the detail, and [`MAX_EVENTS`] timeline entries.

mod deaths;
mod engagements;
mod snapshot;
mod timeline;
mod unit_value;

use std::collections::{HashMap, HashSet, VecDeque};

use bw_dat::{TechId, UnitId, UpgradeId};
use overlay_ui::observer::opening::Started;
use overlay_ui::observer::{GraphSeries, RaceView, Significance, TimelineEventKind, advantage};

pub(crate) use deaths::Death;
pub(crate) use snapshot::{
    GameSnapshot, SCORE_UNITS_KILLED, SCORE_UNITS_LOST, SCORE_UNITS_PRODUCED, control_group_units,
    read_snapshot, supply,
};
pub(crate) use unit_value::DatUnits;

use snapshot::{PlayerSnapshot, ResearchLevels, RosterUnit};
use timeline::Baseline;
use unit_value::{
    HalfCost, ResearchCatalog, UnitCatalog, counted_from_creation, counts_as_army, invested_cost,
    morph_cost, owned_cost,
};

use crate::bw::commands::NUMBER_KEY_GROUPS;

/// How many players the game keeps playable slots for, which is as many as anything here reports on.
pub const MAX_PLAYERS: usize = 8;

/// How many frames apart two samples are. Twenty-four frames is one second at the speed every
/// competitive game and almost every replay runs at, which is what makes a sample a second.
const SAMPLE_INTERVAL_FRAMES: u32 = 24;

/// How many rows of samples are kept at full detail: two hours of game time.
const MAX_SAMPLES: usize = 2 * 60 * 60;

/// How far back a rate is measured, in frames. A minute is long enough that one worker walking to
/// a new patch does not move the number, and short enough that a base lost is visible at once.
const INCOME_WINDOW_FRAMES: u32 = 60 * SAMPLE_INTERVAL_FRAMES;

/// How many timeline entries are kept, a replay's seek bar marking every one of them.
///
/// A long eight-player game finishes a few thousand buildings, upgrades and researches between its
/// players, so no real game reaches this: it only stops a map that churns out buildings forever
/// from growing without end, and such a map loses its oldest entries first. About twenty bytes
/// each, so a third of a megabyte when full.
const MAX_EVENTS: usize = 16 * 1024;

/// How many deaths are kept: a long game with big armies on both sides loses a few thousand units,
/// at a few bytes each.
const MAX_DEATHS: usize = 1 << 16;

/// The zerg buildings, by unit id: one turning into another is logged as what it is becoming.
const ZERG_BUILDINGS: std::ops::RangeInclusive<u16> = 130..=149;

/// How many samples' baselines are kept to compare a re-simulated sample against. A rollback
/// reaches back a handful of frames, which is never more than a second or two of samples.
const BASELINES_KEPT: usize = 4;

/// How many unit, upgrade and technology entries are walked. These are the counts the game's own
/// fixed-size tables hold; a mod with more entries than this is simply not reported on past them.
const UNIT_ID_COUNT: u32 = 0xe4;
const UPGRADE_COUNT: u32 = 0x3d;
const TECH_COUNT: u32 = 0x2c;

/// How long a number key has to go without being used before it is worth pointing out, in frames.
///
/// A minute of game time. Long enough that a group a player is cycling through stays lit, short
/// enough that an army parked at home while its owner macros is called out while it still matters.
const STALE_FRAMES: u32 = 60 * SAMPLE_INTERVAL_FRAMES;

/// Whether a frame the simulation steps again comes out the way it did the first time.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Resimulation {
    /// It does: a replay plays the same commands every time, so a seek that goes back over frames
    /// already sampled can only sample them again as they were.
    Identical,
    /// It may not: a rollback steps frames again because inputs they were first simulated without
    /// have arrived, so what was sampled from them is out of date.
    MayDiffer,
}

/// One second of one player's game.
///
/// Every field is a level rather than a rate: rates are differences between two of these, which is
/// what keeps a sample true of the moment it was taken even after the window a rate is read over
/// changes.
#[derive(Copy, Clone, Default)]
pub struct Sample {
    /// Everything this player has ever gathered, which only climbs.
    pub gathered_minerals: u32,
    pub gathered_gas: u32,
    /// What their standing army cost to build.
    pub army_minerals: u32,
    pub army_gas: u32,
    /// How many workers they own, and how many of those are standing still.
    pub workers: u32,
    pub idle_workers: u32,
    /// Supply in the units the game shows, not the halved ones it counts in.
    pub supply_used: u32,
    /// The supply their finished units that are not workers take, in the halves the game counts
    /// in.
    pub army_supply_halves: u32,
    pub units_killed: u32,
    pub units_lost: u32,
    /// What everything they have killed was worth, by the game's own destroy scores.
    pub kills_score: u32,
    /// What every building they have destroyed was worth, the same way.
    pub razings_score: u32,
    pub worker_kills: u32,
    pub worker_losses: u32,
    /// What everything they own cost, all told: units and buildings standing or being made, and
    /// research done or underway (see [`owned_cost`]).
    pub owned_minerals: u32,
    pub owned_gas: u32,
    /// What they have on hand and not yet spent.
    pub bank_minerals: u32,
    pub bank_gas: u32,
    /// How many tiles of the map they can see.
    pub tiles_seen: u32,
    /// The minerals left in every field whose nearest working town hall is theirs and close enough
    /// to mine it from (see [`minerals_left_by_player`]).
    pub minerals_left: u32,
    /// What they have mined and lost lately, carried on from the sample before (see
    /// [`recent_since`]).
    pub recent: advantage::Recent,
    /// What their army is made of and where it stands against everyone else's
    /// ([`advantage::armies`]).
    pub armies: advantage::Armies,
    /// How many of the other players' standing structures they have had in sight at some sample,
    /// and how many there are: their scouting, as the advantage reads it
    /// ([`advantage::Side::scouted`]).
    pub structures_scouted: u32,
    pub structures_standing: u32,
    /// Whether they had left the game or been beaten by then. The game takes away whatever such a
    /// player had, so none of the rest is a reading of their game any more.
    pub out: bool,
}

impl Sample {
    /// What this player's army is worth in both resources together, which is the one number a
    /// graph of an army plots.
    pub fn army_value(&self) -> u32 {
        self.army_minerals.saturating_add(self.army_gas)
    }

    /// Everything gathered so far in both resources together.
    fn gathered(&self) -> u32 {
        self.gathered_minerals.saturating_add(self.gathered_gas)
    }

    /// Everything gathered so far, in minerals with gas at half.
    fn mined_value(&self) -> f64 {
        f64::from(self.gathered_minerals) + f64::from(self.gathered_gas) / 2.0
    }

    /// Everything owned and banked, in minerals with gas at half.
    fn kept_value(&self) -> f64 {
        f64::from(self.owned_minerals)
            + f64::from(self.bank_minerals)
            + (f64::from(self.owned_gas) + f64::from(self.bank_gas)) / 2.0
    }
}

/// A player's recent mining and losses as `sample`, taken on `frame`, has them: `before`'s, taken
/// on `before_frame`, carried over the frames between with what was mined since, and lost since
/// (mined and not kept as owned or banked), spread over them ([`advantage::Recent::after`]), so a
/// stretch the samples skipped counts as it would sampled. The first sample a game has holds
/// nothing yet.
fn recent_since(before: Option<(&Sample, u32)>, sample: &Sample, frame: u32) -> advantage::Recent {
    let Some((before, before_frame)) = before else {
        return advantage::Recent::default();
    };
    before.recent.after(
        advantage::minutes(frame - before_frame),
        (sample.mined_value() - before.mined_value()) as f32,
        (sample.kept_value() - before.kept_value()) as f32,
    )
}

/// A structure the sampler saw: on the first sample that showed it as its kind, so a zerg building
/// turning into another is seen again as what it becomes.
#[derive(Copy, Clone, Debug)]
struct Seen {
    unique_id: u32,
    player: u8,
    started: Started,
    /// Whether it was there at the game's first sample: where its player starts, and no part of
    /// their opening.
    at_start: bool,
}

/// Every player's sample from one frame.
#[derive(Copy, Clone)]
struct SampleRow {
    frame: u32,
    players: [Sample; MAX_PLAYERS],
}

/// What a timeline entry is about, which is how the panel picks the icon it draws.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum TimelineSubject {
    Unit(UnitId),
    Upgrade(UpgradeId),
    Tech(TechId),
}

/// One moment worth putting a clock on.
#[derive(Copy, Clone, Debug)]
pub struct TimelineEvent {
    /// The frame it happened on. Frames rather than seconds, because turning one into the other
    /// needs the speed the game was recorded at, which only the draw path knows.
    pub frame: u32,
    /// The frame of the sample that recorded it: the same, but for something only judged once it
    /// was over, such as a fight, which is put at the moment it began.
    pub recorded: u32,
    pub player: u8,
    pub kind: TimelineEventKind,
    pub significance: Significance,
    pub subject: TimelineSubject,
    /// Where on the map it happened, in map pixels: the building that finished or that the research
    /// runs in. `None` where the sampler could not tell which building it was.
    pub position: Option<(i16, i16)>,
}

/// One of a player's number-key selection groups, as the last sample found it.
#[derive(Copy, Clone)]
pub struct ControlGroup {
    /// The digit the group answers to.
    pub key: u8,
    /// What the group is mostly made of, which is the icon it is named by.
    pub unit_id: UnitId,
    /// The other kind in a group made of two, or `None` for a group that is one thing.
    pub secondary_unit_id: Option<UnitId>,
    /// How many living units are in it.
    pub count: u32,
    /// Whether the group is a building. The game lets a group hold twelve units or one building, so
    /// a building group is one building, and a count of it says nothing.
    pub building: bool,
    /// Whether its key has gone long enough without being used (bound, recalled or added to) to be
    /// worth pointing out.
    pub stale: bool,
}

/// The sampler. See the module docs.
pub struct GameStats {
    /// Sorted by frame, one row per sample.
    rows: Vec<SampleRow>,
    /// Sorted by frame.
    events: Vec<TimelineEvent>,
    /// Every unit seen to die, sorted by frame.
    deaths: Vec<Death>,
    /// What the newest samples left behind to be compared against, oldest first.
    baselines: VecDeque<Baseline>,
    /// Every structure seen through the opening ([`advantage::OPENING_LOG_FRAMES`]), oldest
    /// first, which is what an opening is read from ([`advantage::opening_value`]).
    openings: Vec<Seen>,
    /// Every structure a player has had in sight at some sample, by (that player, its unique id),
    /// with the frame of the first sample that found it in their sight.
    scouted: HashMap<(u8, u32), u32>,
    /// What each player has on their number keys, replaced whole every sample: a group is what it
    /// is right now, and nothing here is read against what it was.
    control_groups: [Vec<ControlGroup>; MAX_PLAYERS],
    /// The frames each player used each of their number keys on, sorted, one list per key. Kept by
    /// frame like the rest of the history, so a seek reads them as of the frame it lands on. A
    /// rollback only steps a frame again to run a turn that arrived late, which adds uses and never
    /// takes one away, so none of these is forgotten for one.
    key_uses: [[Vec<u32>; NUMBER_KEY_GROUPS]; MAX_PLAYERS],
    /// How much of the map each player could see as of the last sample, or `None` before one.
    vision: Option<MapVision>,
    /// The research every player had as the first sample found it, which they were given rather
    /// than paid for: a melee game hands each race a few technologies from the start.
    research_at_start: Option<ResearchLevels>,
    /// Every unit seen to change hands, Mind Control's, as (the frame of the sample that found it,
    /// its unique id), oldest first. It is its old owner's loss and its new owner's gain of nothing,
    /// so it counts toward nobody's score from then on.
    taken: Vec<(u32, u32)>,
    /// The frame `control_groups` and `vision` were read on.
    current_state_frame: Option<u32>,
    /// The last frame of the replay being watched, after which nothing more is sampled.
    end_frame: Option<u32>,
    /// Counts every change to `rows` or `events`, and is never reset, so a [`HistoryStamp`] taken
    /// before a [`clear`](Self::clear) never matches one taken after it.
    generation: u64,
    /// The `generation` that `rows` and `events` last changed in.
    rows_changed: u64,
    events_changed: u64,
}

/// Which of the sampler's history a reader is looking at: two readings with equal stamps read the
/// same entries, so whatever was worked out from one holds for the other.
///
/// The history only changes at a sample, while it is read every frame, and the stretch of it read
/// moves with a replay's seek without anything being sampled.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct HistoryStamp {
    changed: u64,
    shown: usize,
}

/// How much of the map is in sight, read off the game's own per-tile visibility.
///
/// Kept as a count of the map's tiles for every combination of players that cannot see them, which
/// is what each tile records: one bit per player, set while that player has no vision of it. Any set
/// of players' share of the map comes out of those counts without walking the map again.
pub struct MapVision {
    hidden_from: Box<[u32; 256]>,
    total: u32,
}

impl MapVision {
    /// Counts the map's tiles by who cannot see them.
    pub fn read(tile_flags: &[u32]) -> MapVision {
        let mut hidden_from = Box::new([0u32; 256]);
        for &flags in tile_flags {
            hidden_from[(flags & 0xff) as usize] += 1;
        }
        MapVision {
            hidden_from,
            total: tile_flags.len() as u32,
        }
    }

    /// The share of the map, from 0 to 1, that at least one of `players` (a mask of player ids
    /// 0 to 7) can see.
    pub fn seen_by(&self, players: u8) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        self.tiles_seen_by(players) as f32 / self.total as f32
    }

    /// How many of the map's tiles at least one of `players` (a mask of player ids 0 to 7) can see.
    pub fn tiles_seen_by(&self, players: u8) -> u32 {
        (0..=255u8)
            .filter(|&hidden| !hidden & players != 0)
            .map(|hidden| self.hidden_from[hidden as usize])
            .sum()
    }
}

impl GameStats {
    pub fn new() -> GameStats {
        GameStats {
            rows: Vec::new(),
            events: Vec::new(),
            deaths: Vec::new(),
            baselines: VecDeque::new(),
            openings: Vec::new(),
            scouted: HashMap::new(),
            control_groups: Default::default(),
            key_uses: Default::default(),
            vision: None,
            research_at_start: None,
            taken: Vec::new(),
            current_state_frame: None,
            end_frame: None,
            generation: 0,
            rows_changed: 0,
            events_changed: 0,
        }
    }

    /// Forgets the game, for a game that is about to start, or to be simulated again from frame
    /// zero when a replay seek is left to the game itself.
    pub fn clear(&mut self) {
        let generation = self.generation + 1;
        *self = GameStats {
            generation,
            rows_changed: generation,
            events_changed: generation,
            ..GameStats::new()
        };
    }

    /// Records the last frame of the replay being watched, `None` for a game still being played,
    /// whose end is only known as its players leave it.
    pub fn set_end_frame(&mut self, end_frame: Option<u32>) {
        self.end_frame = end_frame;
    }

    /// Records that `player` used number key `key` on `frame`: bound the selection to it, recalled
    /// it or added the selection to it.
    ///
    /// One use is kept for each sample interval at most: a key pressed again within one is dated by
    /// the earlier press, under a second off against the minute a key takes to be pointed out. A
    /// frame stepped again with the same commands records nothing new, and a long game keeps its
    /// older uses at half the detail, as it does its samples.
    pub fn number_key_used(&mut self, player: u8, key: u8, frame: u32) {
        let Some(frames) = self
            .key_uses
            .get_mut(player as usize)
            .and_then(|keys| keys.get_mut(key as usize))
        else {
            return;
        };
        let index = frames.partition_point(|&used| used <= frame);
        if index
            .checked_sub(1)
            .is_some_and(|before| frame - frames[before] < SAMPLE_INTERVAL_FRAMES)
        {
            return;
        }
        // A use stepped late, just before one already kept in the same interval, takes its place.
        if let Some(after) = frames.get_mut(index)
            && *after - frame < SAMPLE_INTERVAL_FRAMES
        {
            *after = frame;
            return;
        }
        frames.insert(index, frame);
        if frames.len() >= MAX_SAMPLES {
            thin_older_half(frames);
        }
    }

    /// Takes a sample of the frame the simulation just stepped to, if one is due on it, through
    /// `read`.
    pub fn step(
        &mut self,
        frame: u32,
        resimulation: Resimulation,
        catalog: &(impl UnitCatalog + ResearchCatalog),
        read: impl FnOnce() -> GameSnapshot,
    ) {
        if frame.is_multiple_of(SAMPLE_INTERVAL_FRAMES) {
            self.apply(read(), resimulation, catalog);
        }
    }

    /// Whether what the game is like right now (number keys, vision) was read too far from `frame`
    /// for the frame on screen to show it. Sampling keeps it within one interval while the
    /// simulation plays on; only a replay seek moves the frame anywhere else, and a paused replay
    /// then stays there with nothing stepped to read it again.
    pub fn current_state_stale(&self, frame: u32) -> bool {
        self.current_state_frame
            .is_some_and(|read| frame < read || frame - read >= SAMPLE_INTERVAL_FRAMES)
    }

    /// Takes what the game is like right now out of `snapshot`, leaving its history alone.
    pub fn refresh_current_state(
        &mut self,
        mut snapshot: GameSnapshot,
        catalog: &impl UnitCatalog,
    ) {
        self.take_current_state(&mut snapshot, catalog);
    }

    fn take_current_state(&mut self, snapshot: &mut GameSnapshot, catalog: &impl UnitCatalog) {
        self.vision = snapshot.vision.take();
        for ((groups, key_uses), player) in self
            .control_groups
            .iter_mut()
            .zip(&self.key_uses)
            .zip(&snapshot.players)
        {
            *groups = read_control_groups(player, key_uses, snapshot.frame, catalog);
        }
        self.current_state_frame = Some(snapshot.frame);
    }

    /// The frame the newest sample was taken on.
    fn sampled_through(&self) -> Option<u32> {
        self.rows.last().map(|row| row.frame)
    }

    /// Records one sample, and everything that changed since the one before it.
    ///
    /// A frame already sampled is only recorded again when re-simulating it may have changed it;
    /// then everything from it on is forgotten first and worked out afresh. Either way, what the
    /// game has on its number keys and in sight is taken from this sample, since those are read as
    /// they are now rather than as history.
    pub fn apply(
        &mut self,
        mut snapshot: GameSnapshot,
        resimulation: Resimulation,
        catalog: &(impl UnitCatalog + ResearchCatalog),
    ) {
        let frame = snapshot.frame;
        self.take_current_state(&mut snapshot, catalog);
        let events_before = self.events.len();
        if self
            .sampled_through()
            .is_some_and(|through| frame <= through)
        {
            match resimulation {
                Resimulation::Identical => return,
                Resimulation::MayDiffer => self.forget_from(frame),
            }
        }
        let events_forgotten = self.events.len() != events_before;
        if let Some(newest) = self.baselines.back() {
            record_taken(&newest.roster, &snapshot.roster, frame, &mut self.taken);
        }
        let research_at_start = self
            .research_at_start
            .get_or_insert_with(|| snapshot.research.clone());
        let mut players = player_samples(&snapshot, catalog);
        let owned = owned_by_player(&snapshot, research_at_start, &self.taken, catalog);
        // The advantage reads a one-on-one only: in a game of more players nobody's army is read,
        // and working out where every army stands against everyone else's would be for nothing.
        let owners = snapshot
            .pieces
            .iter()
            .fold(0u8, |owners, piece| owners | 1 << piece.player);
        let armies = match owners.count_ones() <= 2 {
            true => advantage::armies::<MAX_PLAYERS>(&snapshot.pieces),
            false => [advantage::Armies::default(); MAX_PLAYERS],
        };
        self.record_scouting(&snapshot);
        // Anything sampled from this frame on was forgotten above, so the newest row is the one
        // before it.
        let before = self.rows.last();
        for (player, sample) in players.iter_mut().enumerate() {
            (sample.owned_minerals, sample.owned_gas) = owned[player].whole();
            sample.tiles_seen = self
                .vision
                .as_ref()
                .map_or(0, |vision| vision.tiles_seen_by(1 << player));
            sample.recent = recent_since(
                before.map(|row| (&row.players[player], row.frame)),
                sample,
                frame,
            );
            sample.armies = armies[player];
            (sample.structures_scouted, sample.structures_standing) =
                scouting_counts(&self.scouted, &snapshot, player as u8);
        }
        self.record_openings(&snapshot);
        let row = SampleRow { frame, players };
        // Events are only worked out against the sample one interval before this one. Anything
        // else is a gap the samples skipped over, and whatever happened in it can't be put at a
        // time.
        let previous = self
            .baselines
            .back()
            .filter(|baseline| baseline.frame.checked_add(SAMPLE_INTERVAL_FRAMES) == Some(frame));
        let mut fresh_deaths = Vec::new();
        if let Some(previous) = previous {
            let out = snapshot.players.each_ref().map(|player| player.out);
            deaths::record(
                &previous.roster,
                &snapshot.roster,
                out,
                frame,
                &mut fresh_deaths,
            );
            self.deaths.extend_from_slice(&fresh_deaths);
            let excess = self.deaths.len().saturating_sub(MAX_DEATHS);
            self.deaths.drain(..excess);
        }
        let now = standing(&row, &snapshot);
        let before = previous
            .and(self.rows.last())
            .map(|row| standing(row, &snapshot))
            .unwrap_or_default();
        let mut events = Vec::new();
        let engagements = engagements::advance(
            previous.map(|previous| &previous.engagements),
            &fresh_deaths,
            &engagements::Moment {
                before: &before,
                now: &now,
                rosters: [
                    previous.map_or(&[][..], |previous| &previous.roster),
                    &snapshot.roster,
                ],
                frame,
                last_sample: self
                    .end_frame
                    .is_some_and(|end| frame + SAMPLE_INTERVAL_FRAMES > end),
            },
            catalog,
            &mut events,
        );
        // What each player has ever built carries on from the newest baseline even across a gap
        // the samples skipped, so a building after one is still judged by how many came before it.
        let built = self.baselines.back().map(|newest| newest.built.clone());
        let mut baseline = timeline::advance(previous, built, snapshot, catalog, &mut events);
        baseline.engagements = engagements;
        self.generation += 1;
        self.rows_changed = self.generation;
        if events_forgotten || !events.is_empty() {
            self.events_changed = self.generation;
        }
        self.keep_events(events);
        if self.rows.len() >= MAX_SAMPLES {
            // A graph of a long game is a few hundred points wide, so its start loses nothing at
            // one sample every few seconds, and rates are measured by the frames between samples
            // so they stay true.
            thin_older_half(&mut self.rows);
        }
        self.rows.push(row);
        if self.baselines.len() == BASELINES_KEPT {
            self.baselines.pop_front();
        }
        self.baselines.push_back(baseline);
    }

    /// Adds a sample's events to the timeline in the order they happened, which for one judged
    /// after it was over is earlier than the sample, dropping its oldest past [`MAX_EVENTS`].
    fn keep_events(&mut self, events: Vec<TimelineEvent>) {
        for event in events {
            let at = self
                .events
                .partition_point(|kept| kept.frame <= event.frame);
            self.events.insert(at, event);
        }
        let excess = self.events.len().saturating_sub(MAX_EVENTS);
        self.events.drain(..excess);
    }

    /// Logs every structure in a player's sight on `snapshot` that no sample before it had found
    /// in their sight, the player's own left out.
    fn record_scouting(&mut self, snapshot: &GameSnapshot) {
        for structure in &snapshot.sightings {
            for player in 0..MAX_PLAYERS as u8 {
                if player != structure.player && structure.seen_by & 1 << player != 0 {
                    self.scouted
                        .entry((player, structure.unique_id))
                        .or_insert(snapshot.frame);
                }
            }
        }
    }

    /// Logs every structure `snapshot` shows that no sample before it showed as its kind, through
    /// the opening: a building as what it is, a zerg building turning into another as what it is
    /// becoming. Those the game's first sample shows are where each player starts.
    fn record_openings(&mut self, snapshot: &GameSnapshot) {
        if snapshot.frame > advantage::OPENING_LOG_FRAMES {
            return;
        }
        let at_start = self.rows.is_empty();
        for unit in &snapshot.roster {
            if unit.unit_id.0 < advantage::FIRST_BUILDING {
                continue;
            }
            let unit_id = match ZERG_BUILDINGS.contains(&unit.unit_id.0) {
                true => snapshot
                    .morphs
                    .iter()
                    .find(|morph| morph.unique_id == unit.unique_id)
                    .map_or(unit.unit_id, |morph| morph.into),
                false => unit.unit_id,
            };
            let seen = self
                .openings
                .iter()
                .any(|seen| seen.unique_id == unit.unique_id && seen.started.unit_id == unit_id.0);
            if !seen {
                self.openings.push(Seen {
                    unique_id: unit.unique_id,
                    player: unit.player,
                    started: Started {
                        frame: snapshot.frame,
                        unit_id: unit_id.0,
                        tile: (
                            i32::from(unit.x).div_euclid(32),
                            i32::from(unit.y).div_euclid(32),
                        ),
                    },
                    at_start,
                });
            }
        }
    }

    /// Forgets every sample and event from `frame` on, for frames about to be simulated again
    /// differently.
    fn forget_from(&mut self, frame: u32) {
        self.openings.retain(|seen| seen.started.frame < frame);
        self.scouted.retain(|_, &mut seen| seen < frame);
        self.rows
            .truncate(self.rows.partition_point(|row| row.frame < frame));
        // An event judged after it was over can have happened before `frame` and been recorded
        // after it, by a sample that is being taken again.
        self.events
            .retain(|event| event.frame < frame && event.recorded < frame);
        self.deaths
            .truncate(self.deaths.partition_point(|death| death.frame < frame));
        self.taken
            .truncate(self.taken.partition_point(|&(taken, _)| taken < frame));
        while self
            .baselines
            .back()
            .is_some_and(|baseline| baseline.frame >= frame)
        {
            self.baselines.pop_back();
        }
    }

    /// The history as it stood on `frame`, which is the frame on screen: a replay that seeked back
    /// keeps what it recorded past it, and none of that has happened yet as far as the watcher is
    /// concerned.
    pub fn as_of(&self, frame: u32) -> StatsAsOf<'_> {
        StatsAsOf {
            rows: &self.rows[..self.rows.partition_point(|row| row.frame <= frame)],
            events: &self.events[..self.events.partition_point(|event| event.frame <= frame)],
            stats: self,
        }
    }
}

/// A record of what the sampler took and worked out, for tuning what it reports against real games.
#[cfg(debug_assertions)]
impl GameStats {
    /// Every death, timeline event and sample recorded after `frame`, as lines of comma-separated
    /// values, with the frame the newest of them is from.
    pub fn debug_lines_after(&self, frame: u32) -> (Vec<String>, u32) {
        let mut lines = Vec::new();
        let mut newest = frame;
        for row in self.rows.iter().filter(|row| row.frame > frame) {
            let players = row
                .players
                .iter()
                .map(|sample| {
                    format!(
                        "{},{},{},{},{},{}",
                        sample.army_value(),
                        sample.workers,
                        sample.supply_used,
                        sample.units_killed,
                        sample.units_lost,
                        sample.kills_score,
                    )
                })
                .collect::<Vec<_>>();
            lines.push(format!("sample,{},{}", row.frame, players.join(",")));
            newest = newest.max(row.frame);
        }
        for death in self.deaths.iter().filter(|death| death.frame > frame) {
            lines.push(format!(
                "death,{},{},{},{},{},{}",
                death.frame,
                death.player,
                death.unit_id.0,
                u8::from(death.completed),
                death.x,
                death.y,
            ));
        }
        for event in self.events.iter().filter(|event| event.recorded > frame) {
            let (x, y) = event.position.unwrap_or((-1, -1));
            lines.push(format!(
                "event,{},{},{:?},{:?},{x},{y},{:?}",
                event.frame, event.player, event.kind, event.subject, event.significance,
            ));
        }
        (lines, newest)
    }
}

/// The sampler's history up to one frame. See [`GameStats::as_of`].
pub struct StatsAsOf<'a> {
    rows: &'a [SampleRow],
    events: &'a [TimelineEvent],
    stats: &'a GameStats,
}

impl<'a> StatsAsOf<'a> {
    /// Which samples this reads.
    pub fn samples_stamp(&self) -> HistoryStamp {
        HistoryStamp {
            changed: self.stats.rows_changed,
            shown: self.rows.len(),
        }
    }

    /// Which timeline entries this reads.
    pub fn events_stamp(&self) -> HistoryStamp {
        HistoryStamp {
            changed: self.stats.events_changed,
            shown: self.events.len(),
        }
    }

    /// How much of the map each player could see as of the last sample.
    pub fn vision(&self) -> Option<&MapVision> {
        self.stats.vision.as_ref()
    }

    /// What a player has on their number keys, as of the last sample.
    pub fn control_groups(&self, player: u8) -> &[ControlGroup] {
        match self.stats.control_groups.get(player as usize) {
            Some(groups) => groups,
            None => &[],
        }
    }

    /// The most recent sample for a player, or `None` before the first one is taken.
    pub fn latest(&self, player: u8) -> Option<&Sample> {
        self.rows.last()?.players.get(player as usize)
    }

    /// What a player gathered of each resource over the last minute of game time.
    ///
    /// Measured over however much history there is when there is less than a minute of it, and
    /// scaled up to the minute it is quoted as, so an opening reads as the rate it is running at
    /// rather than as a fraction of one.
    pub fn income_per_minute(&self, player: u8) -> (u32, u32) {
        if player as usize >= MAX_PLAYERS {
            return (0, 0);
        }
        let Some(latest) = self.rows.len().checked_sub(1) else {
            return (0, 0);
        };
        let window = income_window(self.rows, latest);
        let player = player as usize;
        (
            income_over(window, player, |sample| sample.gathered_minerals),
            income_over(window, player, |sample| sample.gathered_gas),
        )
    }

    /// How much more a player gathered over the last minute of game time than over the minute
    /// before it, minerals and gas together, per minute: negative where their income fell. `None`
    /// until there are two whole minutes to compare.
    pub fn income_trend(&self, player: u8) -> Option<i32> {
        if player as usize >= MAX_PLAYERS {
            return None;
        }
        let player = player as usize;
        let latest = self.rows.last()?;
        let minute_ago =
            row_at_or_before(self.rows, latest.frame.checked_sub(INCOME_WINDOW_FRAMES)?)?;
        let two_minutes_ago = row_at_or_before(
            self.rows,
            latest.frame.checked_sub(INCOME_WINDOW_FRAMES * 2)?,
        )?;
        let gathered = |row: &SampleRow| row.players[player].gathered();
        let recent = per_minute(
            gathered(latest),
            latest.frame,
            gathered(minute_ago),
            minute_ago.frame,
        )?;
        let before = per_minute(
            gathered(minute_ago),
            minute_ago.frame,
            gathered(two_minutes_ago),
            two_minutes_ago.frame,
        )?;
        let trend = i64::from(recent) - i64::from(before);
        Some(trend.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
    }

    /// One player's history of `series`, read at no more than `points` moments a fixed number of
    /// frames apart from the first sample, and at the last (see [`thinned`]).
    ///
    /// Thinned rather than handed over whole, because a graph is a few hundred points wide and an
    /// hour of game time is thousands of samples: everything past one value per point is line
    /// segments shorter than a pixel. Spaced by frame rather than by sample, so a stretch the
    /// samples are sparse over takes up the time it lasted.
    ///
    /// An advantage is not one player's to plot: it is two players' together, read off their
    /// lead by [`advantage_series`](Self::advantage_series), and nothing is read for it here.
    pub fn series(&self, player: u8, series: GraphSeries, points: usize) -> Vec<f32> {
        if player as usize >= MAX_PLAYERS || series == GraphSeries::Advantage {
            return Vec::new();
        }
        thinned(self.rows, points)
            .map(|index| value_at(self.rows, index, player as usize, series))
            .collect()
    }

    /// How far the first of two players is ahead of the second, each unit doubling their odds
    /// ([`advantage::lead`]), behind where negative, read at the same moments
    /// [`series`](Self::series) reads one player's history at. No value (NaN, which the plot leaves
    /// blank) before the matchup's reading begins, and wherever a race is not yet known to read it
    /// by.
    ///
    /// Once either of them is out of the game, by leaving or by being beaten, the lead holds at the
    /// last sample before then: the game takes away what they had, which no reading of it would
    /// survive, and the game is decided anyway.
    pub fn advantage_series(&self, players: [(u8, RaceView); 2], points: usize) -> Vec<f32> {
        if players
            .iter()
            .any(|&(player, _)| player as usize >= MAX_PLAYERS)
        {
            return Vec::new();
        }
        let openings = opening_values(&self.stats.openings, players);
        let lead = |row: &SampleRow| lead_at(row, players, openings);
        let out = |row: &SampleRow| {
            players
                .iter()
                .any(|&(player, _)| row.players[player as usize].out)
        };
        // The first sample either player is out in, and the lead every sample from it on reads.
        let held = self.rows.iter().position(out).map(|first| {
            let last = first.checked_sub(1).map(|before| lead(&self.rows[before]));
            (first, last.unwrap_or(f32::NAN))
        });
        thinned(self.rows, points)
            .map(|index| match held {
                Some((first, last)) if index >= first => last,
                _ => lead(&self.rows[index]),
            })
            .collect()
    }

    /// Whether a player has owned anything, or used any supply, at some sample: a slot that never
    /// has is not one the game was played from, such as one a Use Map Settings map leaves to an
    /// observer.
    pub fn fielded(&self, player: u8) -> bool {
        self.rows.iter().any(|row| {
            row.players.get(player as usize).is_some_and(|sample| {
                sample.owned_minerals > 0 || sample.owned_gas > 0 || sample.supply_used > 0
            })
        })
    }

    /// How far past the point before it the last point of a [`series`](Self::series) no more than
    /// `points` wide was read, as a share of the spacing between the others: 1 when the present
    /// falls on the spacing, as it does for every point until a game has more samples than points.
    pub fn graph_last_step(&self, points: usize) -> f32 {
        match GraphGrid::of(self.rows, points) {
            Some(grid) if grid.past > 0 => grid.past as f32 / grid.stride as f32,
            _ => 1.0,
        }
    }

    /// What has happened, newest first.
    pub fn events(&self) -> impl Iterator<Item = &'a TimelineEvent> + use<'a> {
        self.events.iter().rev()
    }
}

/// Which of `rows` a plot no more than `points` wide reads (see [`StatsAsOf::series`]): one every
/// [`graph_stride`] frames from the first, each the newest at or before its frame, and then the
/// last row, so the line reaches the present. Nothing for fewer than two rows.
///
/// The frames read are fixed steps from the first row rather than the span divided evenly, so a
/// moment already plotted is read from the same row on every later frame. Dividing the span anew
/// as it grew would read each point from a slightly different row every sample, and a series that
/// moves a lot from one sample to the next, such as income, would shake along its whole length.
/// The last row usually falls part of a step past the one before it;
/// [`StatsAsOf::graph_last_step`] says how far, so the plot draws it, and reads its time, there.
fn thinned(rows: &[SampleRow], points: usize) -> impl Iterator<Item = usize> + use<'_> {
    let grid = GraphGrid::of(rows, points);
    let (first, stride, steps) =
        grid.map_or((0, 1, 0), |grid| (grid.first, grid.stride, grid.steps));
    let last = grid.filter(|grid| grid.past > 0).map(|_| rows.len() - 1);
    (0..steps)
        .map(move |step| {
            let frame = first + step * stride;
            rows.partition_point(|row| u64::from(row.frame) <= frame)
                .saturating_sub(1)
        })
        .chain(last)
}

/// Where a plot no more than some number of points wide reads its rows (see [`thinned`]), worked
/// out once for both the rows it reads and where the last of them is drawn.
#[derive(Copy, Clone)]
struct GraphGrid {
    /// The first row's frame, which the steps are counted from.
    first: u64,
    /// The frames between steps (see [`graph_stride`]).
    stride: u64,
    /// How many whole steps there are from the first row to the last, the first row's included.
    steps: u64,
    /// How many frames past the last whole step the last row is: 0 when it falls on one.
    past: u64,
}

impl GraphGrid {
    /// The grid a plot no more than `points` wide reads `rows` on, or `None` for fewer than two
    /// rows or points, which make no line.
    fn of(rows: &[SampleRow], points: usize) -> Option<GraphGrid> {
        let [first, .., last] = rows else {
            return None;
        };
        if points < 2 {
            return None;
        }
        let first = u64::from(first.frame);
        let span = u64::from(last.frame) - first;
        let stride = graph_stride(span, points);
        Some(GraphGrid {
            first,
            stride,
            steps: span / stride + 1,
            past: span % stride,
        })
    }
}

/// The frames between the points of a plot no more than `points` wide over `span` frames: the
/// sample interval, doubled until the steps across the span fit, with the last row as one more
/// point when it falls between two steps. Doubling keeps every point of the finer spacing that the
/// coarser one still has, so a line that outgrows its spacing loses every other point rather than
/// moving them all; and the points a spacing needs never fall as the span grows, so a line never
/// goes back to a finer one.
fn graph_stride(span: u64, points: usize) -> u64 {
    // Fewer than two points never fit the last row beside a step, and would double forever.
    let points = points.max(2) as u64;
    let mut stride = u64::from(SAMPLE_INTERVAL_FRAMES);
    while span.div_ceil(stride) + 1 > points {
        stride *= 2;
    }
    stride
}

/// How far the first of two players is ahead of the second in `row` ([`advantage::lead`]): no value
/// (NaN) before the matchup's reading begins, and wherever either race is not yet known.
fn lead_at(row: &SampleRow, players: [(u8, RaceView); 2], openings: [f32; 2]) -> f32 {
    let [first, second] = sides_at(row, players, openings);
    advantage::lead(advantage::minutes(row.frame), first, second).unwrap_or(f32::NAN)
}

/// What two players' openings are worth ([`advantage::opening_value`]), in the order given, as
/// `openings` logs them: nothing for a player whose start the log never saw, or while a race is
/// still a random pick. One value a game, since an opening is read from what was started before
/// the matchup's reading begins.
fn opening_values(openings: &[Seen], players: [(u8, RaceView); 2]) -> [f32; 2] {
    let start = |player: u8| {
        openings
            .iter()
            .find(|seen| {
                seen.at_start
                    && seen.player == player
                    && advantage::TOWN_HALLS.contains(&seen.started.unit_id)
            })
            .map(|seen| seen.started.tile)
    };
    let value = |(player, race): (u8, RaceView), (other, other_race): (u8, RaceView)| {
        let (Some(own), Some(theirs)) = (start(player), start(other)) else {
            return 0.0;
        };
        let started: Vec<Started> = openings
            .iter()
            .filter(|seen| !seen.at_start && seen.player == player)
            .map(|seen| seen.started)
            .collect();
        advantage::opening_value(race, other_race, &started, own, theirs).unwrap_or(0.0)
    };
    let [first, second] = players;
    [value(first, second), value(second, first)]
}

/// How many of the other players' structures standing in `snapshot` `player` has had in sight at
/// some sample, by `scouted` ([`GameStats::record_scouting`]), and how many there are.
fn scouting_counts(
    scouted: &HashMap<(u8, u32), u32>,
    snapshot: &GameSnapshot,
    player: u8,
) -> (u32, u32) {
    snapshot
        .sightings
        .iter()
        .filter(|structure| structure.player != player)
        .fold((0, 0), |(seen, standing), structure| {
            let found = scouted.contains_key(&(player, structure.unique_id));
            (seen + u32::from(found), standing + 1)
        })
}

/// Two players' sides as `row` samples them, in the order given, with their openings' values.
fn sides_at(
    row: &SampleRow,
    players: [(u8, RaceView); 2],
    openings: [f32; 2],
) -> [advantage::Side; 2] {
    std::array::from_fn(|i| {
        let (player, race) = players[i];
        let sample = &row.players[player as usize];
        let value = |minerals: u32, gas: u32| minerals as f32 + gas as f32 / 2.0;
        advantage::Side {
            race,
            owned: value(sample.owned_minerals, sample.owned_gas),
            bank: value(sample.bank_minerals, sample.bank_gas),
            tiles_seen: sample.tiles_seen,
            minerals_left: sample.minerals_left as f32,
            workers: sample.workers,
            army_supply: sample.army_supply_halves as f32 / 2.0,
            recent: sample.recent,
            armies: sample.armies,
            opening: openings[i],
            scouted: match sample.structures_standing {
                0 => 1.0,
                standing => sample.structures_scouted as f32 / standing as f32,
            },
        }
    })
}

/// What one player's sample in `rows[index]` is worth on a plot of `series`.
fn value_at(rows: &[SampleRow], index: usize, player: usize, series: GraphSeries) -> f32 {
    let sample = &rows[index].players[player];
    match series {
        GraphSeries::ArmyValue => sample.army_value() as f32,
        // A rate rather than a level, so it is measured over the window ending here.
        GraphSeries::Income => {
            income_over(income_window(rows, index), player, Sample::gathered) as f32
        }
        GraphSeries::Supply => sample.supply_used as f32,
        GraphSeries::Workers => sample.workers as f32,
        GraphSeries::Kills => sample.units_killed as f32,
        // Two players' together, which `series` reads none of: see `advantage_series`.
        GraphSeries::Advantage => f32::NAN,
    }
}

/// The two samples the income at `rows[index]` is measured between: that one, and the newest at
/// least a minute of game time older, or the first where there is less than a minute of history.
///
/// Rates are then taken over the frames actually between the two, so a stretch the samples skipped
/// is averaged over rather than counted as one interval.
fn income_window(rows: &[SampleRow], index: usize) -> (&SampleRow, &SampleRow) {
    let latest = &rows[index];
    let earliest = row_at_or_before(
        &rows[..=index],
        latest.frame.saturating_sub(INCOME_WINDOW_FRAMES),
    )
    .unwrap_or(&rows[0]);
    (latest, earliest)
}

/// How much of what `read` picks out of `player`'s samples was gathered per minute between the two
/// ends of a window.
fn income_over(
    (latest, earliest): (&SampleRow, &SampleRow),
    player: usize,
    read: impl Fn(&Sample) -> u32,
) -> u32 {
    per_minute(
        read(&latest.players[player]),
        latest.frame,
        read(&earliest.players[player]),
        earliest.frame,
    )
    .unwrap_or(0)
}

/// The newest row taken on or before `frame`.
fn row_at_or_before(rows: &[SampleRow], frame: u32) -> Option<&SampleRow> {
    at_or_before(rows, frame, |row| row.frame)
}

/// The last of `items`, sorted by `frame_of`, that is not past `frame`.
fn at_or_before<T>(items: &[T], frame: u32, frame_of: impl Fn(&T) -> u32) -> Option<&T> {
    items[..items.partition_point(|item| frame_of(item) <= frame)].last()
}

/// How much a total that went from `then` at `then_frame` to `now` at `now_frame` grew per minute
/// of game time, or `None` with no time between the two.
fn per_minute(now: u32, now_frame: u32, then: u32, then_frame: u32) -> Option<u32> {
    let elapsed = now_frame
        .checked_sub(then_frame)
        .filter(|&elapsed| elapsed > 0)?;
    let grown = u64::from(now.saturating_sub(then)) * u64::from(INCOME_WINDOW_FRAMES);
    Some((grown / u64::from(elapsed)).min(u64::from(u32::MAX)) as u32)
}

/// Halves the detail of the older half of `items`, keeping its first entry.
fn thin_older_half<T>(items: &mut Vec<T>) {
    let older = items.len() / 2;
    let mut index = 0;
    items.retain(|_| {
        let keep = index >= older || index.is_multiple_of(2);
        index += 1;
        keep
    });
}

/// Each player's standing as `row` has it, with the alliances and departures `snapshot` read.
fn standing(row: &SampleRow, snapshot: &GameSnapshot) -> engagements::Standing {
    engagements::Standing {
        army: row.players.each_ref().map(Sample::army_value),
        workers: row.players.each_ref().map(|sample| sample.workers),
        kills: row.players.each_ref().map(|sample| sample.kills_score),
        razings: row.players.each_ref().map(|sample| sample.razings_score),
        allies: snapshot.players.each_ref().map(|player| player.allies),
        out: snapshot.players.each_ref().map(|player| player.out),
    }
}

/// Every player's sample out of one snapshot.
fn player_samples(snapshot: &GameSnapshot, catalog: &impl UnitCatalog) -> [Sample; MAX_PLAYERS] {
    let mut workers = [0u32; MAX_PLAYERS];
    let mut army_supply_halves = [0u32; MAX_PLAYERS];
    let mut army = [HalfCost::default(); MAX_PLAYERS];
    for (id, counts) in snapshot.completed_units.iter().enumerate() {
        let unit_id = UnitId(id as u16);
        if catalog.is_worker(unit_id) {
            for (workers, &count) in workers.iter_mut().zip(counts) {
                *workers = workers.saturating_add(count);
            }
            continue;
        }
        let supply = catalog.supply_cost(unit_id);
        for (halves, &count) in army_supply_halves.iter_mut().zip(counts) {
            *halves = halves.saturating_add(supply.saturating_mul(count));
        }
        if counts_as_army(catalog, unit_id) {
            let counts = match counted_from_creation(unit_id) {
                true => snapshot.existing_units.get(id).unwrap_or(counts),
                false => counts,
            };
            let cost = invested_cost(catalog, unit_id);
            for (army, &count) in army.iter_mut().zip(counts) {
                *army = army.add(cost.times(count));
            }
        }
    }
    let minerals_left = minerals_left_by_player(snapshot);
    std::array::from_fn(|player| {
        let read = &snapshot.players[player];
        let (army_minerals, army_gas) = army[player].whole();
        Sample {
            gathered_minerals: read.gathered_minerals,
            gathered_gas: read.gathered_gas,
            bank_minerals: read.bank_minerals,
            bank_gas: read.bank_gas,
            army_minerals,
            army_gas,
            workers: workers[player],
            idle_workers: read.idle_workers.min(workers[player]),
            supply_used: read.supply_used,
            army_supply_halves: army_supply_halves[player],
            units_killed: read.units_killed,
            units_lost: read.units_lost,
            kills_score: read.kills_score,
            razings_score: read.razings_score,
            worker_kills: read.worker_kills,
            worker_losses: read.worker_losses,
            minerals_left: minerals_left[player],
            // Filled in by the caller, which has the research the game began with, the map's vision
            // and the samples before.
            owned_minerals: 0,
            owned_gas: 0,
            tiles_seen: 0,
            recent: advantage::Recent::default(),
            armies: advantage::Armies::default(),
            structures_scouted: 0,
            structures_standing: 0,
            out: read.out,
        }
    })
}

/// Adds to `taken` every unit in `after` that a different player owned in `before`, both rosters
/// sorted by unique id, stamped with `frame`.
fn record_taken(
    before: &[RosterUnit],
    after: &[RosterUnit],
    frame: u32,
    taken: &mut Vec<(u32, u32)>,
) {
    for unit in after {
        let changed_hands = before
            .binary_search_by_key(&unit.unique_id, |earlier| earlier.unique_id)
            .is_ok_and(|index| before[index].player != unit.player);
        if changed_hands && !taken.iter().any(|&(_, id)| id == unit.unique_id) {
            taken.push((frame, unit.unique_id));
        }
    }
}

/// What every player owns, all told, for the score their chance of winning is read from: every
/// living unit at what it cost (see [`owned_cost`]), what every egg and morph underway is becoming,
/// every unit paid for in a queue, and every upgrade and technology researched or underway past
/// what they started with. A unit that changed hands (`taken`) counts for nobody, and the second
/// end of a pair of Nydus Canals for nothing.
fn owned_by_player(
    snapshot: &GameSnapshot,
    research_at_start: &ResearchLevels,
    taken: &[(u32, u32)],
    catalog: &(impl UnitCatalog + ResearchCatalog),
) -> [HalfCost; MAX_PLAYERS] {
    let taken: HashSet<u32> = taken.iter().map(|&(_, id)| id).collect();
    let free: HashSet<u32> = snapshot.nydus_exits.iter().copied().collect();
    let mut owned = [HalfCost::default(); MAX_PLAYERS];
    let mut add = |player: u8, cost: HalfCost| {
        if let Some(total) = owned.get_mut(player as usize) {
            *total = total.add(cost);
        }
    };
    for unit in &snapshot.roster {
        if taken.contains(&unit.unique_id) || free.contains(&unit.unique_id) {
            continue;
        }
        let cost = owned_cost(catalog, unit.unit_id);
        // The first of a pair stepping out of its egg is the only one of the two for the frames
        // until it is out, when the game makes the second: until then it is the whole pair.
        let hatching = !unit.completed && catalog.hatches_in_pairs(unit.unit_id);
        add(unit.player, if hatching { cost.times(2) } else { cost });
    }
    for morph in &snapshot.morphs {
        if !taken.contains(&morph.unique_id) {
            add(morph.player, morph_cost(catalog, morph.from, morph.into));
        }
    }
    for queued in &snapshot.queued {
        if !taken.contains(&queued.trainer) {
            add(queued.player, owned_cost(catalog, queued.unit_id));
        }
    }
    for (player, total) in owned.iter_mut().enumerate() {
        *total = total.add(research_spent(
            &snapshot.research,
            research_at_start,
            player,
            catalog,
        ));
    }
    owned
}

/// How far a mineral field can be from the town hall nearest it and still count as that hall's to
/// mine, as a squared distance in pixels: eight tiles, to the nearest tenth of a tile (257.6
/// pixels).
const MINING_REACH_SQUARED: i32 = 66_357;

/// What every player has left to mine: the minerals in every field whose nearest working town hall
/// (landed, and finished or turning into the next tier up) is theirs and within
/// [`MINING_REACH_SQUARED`]. A field nearest an opponent's hall is that opponent's, whoever else
/// could reach it.
fn minerals_left_by_player(snapshot: &GameSnapshot) -> [u32; MAX_PLAYERS] {
    let halls: Vec<_> = snapshot
        .depots
        .iter()
        .filter(|depot| depot.landed)
        .collect();
    let mut left = [0u32; MAX_PLAYERS];
    for field in &snapshot.mineral_fields {
        let nearest = halls
            .iter()
            .map(|hall| {
                let dx = i32::from(hall.x) - i32::from(field.x);
                let dy = i32::from(hall.y) - i32::from(field.y);
                (dx * dx + dy * dy, hall.player)
            })
            .min_by_key(|&(distance, _)| distance);
        if let Some((distance, player)) = nearest
            && distance <= MINING_REACH_SQUARED
            && let Some(total) = left.get_mut(player as usize)
        {
            *total = total.saturating_add(field.minerals);
        }
    }
    left
}

/// What `player` has paid for research: every upgrade level and technology they have or have
/// underway in `research` that they did not already have in `at_start`.
fn research_spent(
    research: &ResearchLevels,
    at_start: &ResearchLevels,
    player: usize,
    catalog: &impl ResearchCatalog,
) -> HalfCost {
    let mut spent = HalfCost::default();
    for id in 0..UPGRADE_COUNT as usize {
        let reached = research.upgrade_level[player][id]
            .saturating_add(u8::from(research.upgrade_in_progress[player][id]));
        for level in at_start.upgrade_level[player][id].saturating_add(1)..=reached {
            spent = spent.add(catalog.upgrade_cost(UpgradeId(id as u16), level));
        }
    }
    for id in 0..TECH_COUNT as usize {
        let has = research.tech_researched[player][id] || research.tech_in_progress[player][id];
        if has && !at_start.tech_researched[player][id] {
            spent = spent.add(catalog.tech_cost(TechId(id as u16)));
        }
    }
    spent
}

/// How small a share of a group its second kind may hold and still be worth naming, as the divisor
/// of the fraction it has to reach.
///
/// A quarter. Below that the group is one thing with strays in it — an army of zealots that a
/// templar walked into is still an army of zealots — and above it the group really was built as a
/// mix, which is a different army and worth saying so.
const COMBO_SHARE_DIVISOR: u32 = 4;

/// One player's number-key groups as `player` read them on `frame`, each dated by the last of the
/// frames in `key_uses` its key was used on.
fn read_control_groups(
    player: &PlayerSnapshot,
    key_uses: &[Vec<u32>; NUMBER_KEY_GROUPS],
    frame: u32,
    catalog: &impl UnitCatalog,
) -> Vec<ControlGroup> {
    player
        .control_groups
        .iter()
        .enumerate()
        .filter_map(|(key, kinds)| {
            let kinds = kinds.as_ref()?;
            let tally: Vec<(UnitId, u32, u32)> = kinds
                .iter()
                .map(|&(id, held)| (id, held, invested_cost(catalog, id).total()))
                .collect();
            let (dominant, runner_up) = group_composition(&tally)?;
            Some(ControlGroup {
                // The game indexes a group by the digit it is bound with.
                key: key as u8,
                unit_id: dominant,
                secondary_unit_id: runner_up,
                count: kinds.iter().map(|&(_, held)| held).sum(),
                building: catalog.is_building(dominant),
                stale: at_or_before(&key_uses[key], frame, |&used| used)
                    .is_some_and(|&used| frame - used > STALE_FRAMES),
            })
        })
        .collect()
}

/// Picks the one or two kinds that name a group, out of its tally of `(kind, units, cost)`.
///
/// The group is named by its commonest kind rather than by its first, because the first entry of a
/// group is whatever happened to be selected when it was bound, while what a caster wants named is
/// the army the group is. Two kinds holding the same number of units are separated by what they
/// cost: the expensive half of a mix is the half the group was built around, and a dropship full of
/// marines is a drop rather than a dropship.
///
/// The runner-up is only named when it holds at least a [`COMBO_SHARE_DIVISOR`]th of the group.
fn group_composition(tally: &[(UnitId, u32, u32)]) -> Option<(UnitId, Option<UnitId>)> {
    let total: u32 = tally.iter().map(|&(_, held, _)| held).sum();
    let leader = (0..tally.len()).max_by_key(|&index| {
        let (_, held, cost) = tally[index];
        (held, cost)
    })?;
    let runner_up = tally
        .iter()
        .enumerate()
        .filter(|&(index, _)| index != leader)
        .max_by_key(|&(_, &(_, held, cost))| (held, cost))
        .filter(|&(_, &(_, held, _))| held.saturating_mul(COMBO_SHARE_DIVISOR) >= total)
        .map(|(_, &(id, _, _))| id);
    Some((tally[leader].0, runner_up))
}

/// Whether a player has left the game or been beaten. `bw_players` is the game's players array.
pub unsafe fn player_out(
    game: bw_dat::Game,
    bw_players: *const crate::bw::Player,
    player: u8,
) -> bool {
    unsafe { snapshot::is_out(game, bw_players, player) }
}

#[cfg(test)]
mod tests {
    use bw_dat::unit;
    use overlay_ui::observer::FightDegree;

    use super::snapshot::{
        BuildingSite, DepotSite, MineralField, Morph, Queued, ResearchLevels, RosterUnit, Sighting,
    };
    use super::unit_value::tests::FakeUnits;
    use super::*;

    const SECOND: u32 = SAMPLE_INTERVAL_FRAMES;
    const MINUTE: u32 = 60 * SECOND;

    /// Player 0's main, and a base far enough from it to be an expansion.
    const MAIN: (i16, i16) = (1000, 1000);
    const NATURAL: (i16, i16) = (2000, 1000);

    /// A game where nothing has happened yet on `frame`, but for player 0 having gathered ten of
    /// each resource every second so far.
    fn snapshot(frame: u32) -> GameSnapshot {
        let mut players: [PlayerSnapshot; MAX_PLAYERS] = Default::default();
        players[0].gathered_minerals = frame / SECOND * 10;
        players[0].gathered_gas = frame / SECOND * 10;
        players[0].start = MAIN;
        GameSnapshot {
            frame,
            players,
            completed_units: vec![[0; MAX_PLAYERS]; UNIT_ID_COUNT as usize].into_boxed_slice(),
            existing_units: vec![[0; MAX_PLAYERS]; UNIT_ID_COUNT as usize].into_boxed_slice(),
            research: ResearchLevels::new(),
            depots: Vec::new(),
            mineral_fields: Vec::new(),
            buildings: Vec::new(),
            research_sites: Vec::new(),
            vision: None,
            roster: Vec::new(),
            pieces: Vec::new(),
            sightings: Vec::new(),
            morphs: Vec::new(),
            queued: Vec::new(),
            nydus_exits: Vec::new(),
        }
    }

    /// Steps `stats` through every frame in `frames`, each with what `game` says the game held then.
    fn play(
        stats: &mut GameStats,
        frames: std::ops::RangeInclusive<u32>,
        resimulation: Resimulation,
        game: impl Fn(u32) -> GameSnapshot,
    ) {
        let units = FakeUnits::standard();
        for frame in frames {
            stats.step(frame, resimulation, &units, || game(frame));
        }
    }

    fn replay(stats: &mut GameStats, frames: std::ops::RangeInclusive<u32>) {
        play(stats, frames, Resimulation::Identical, game_with_barracks);
    }

    /// The game [`snapshot`] describes, with player 0 owning a worker for every second played, so
    /// every sample of their workers is a different value and says which second it was read at.
    fn a_worker_a_second(frame: u32) -> GameSnapshot {
        let mut snapshot = snapshot(frame);
        snapshot.completed_units[unit::SCV.0 as usize][0] = frame / SECOND;
        snapshot
    }

    /// The game [`snapshot`] describes, with player 0 finishing a barracks at ten minutes.
    fn game_with_barracks(frame: u32) -> GameSnapshot {
        let mut snapshot = snapshot(frame);
        if frame >= 10 * MINUTE {
            snapshot.completed_units[unit::BARRACKS.0 as usize][0] = 1;
            snapshot.buildings.push(BuildingSite {
                player: 0,
                unit_id: unit::BARRACKS,
                x: 1100,
                y: 1000,
            });
        }
        snapshot
    }

    /// The frames of the events visible in `stats`, oldest first.
    fn event_frames(stats: &StatsAsOf<'_>) -> Vec<u32> {
        let mut frames: Vec<u32> = stats.events().map(|event| event.frame).collect();
        frames.reverse();
        frames
    }

    fn depot(unique_id: u32, unit_id: UnitId, (x, y): (i16, i16)) -> DepotSite {
        DepotSite {
            player: 0,
            unique_id,
            unit_id,
            x,
            y,
            completed: true,
            landed: true,
        }
    }

    /// Takes one sample a second of each set of depots in `samples`, and returns what was reported
    /// as `(kind, subject, second)`, oldest first.
    fn depot_events(samples: &[Vec<DepotSite>]) -> Vec<(TimelineEventKind, TimelineSubject, u32)> {
        let mut stats = GameStats::new();
        for (index, depots) in samples.iter().enumerate() {
            let frame = (index as u32 + 1) * SECOND;
            let mut snapshot = snapshot(frame);
            snapshot.depots = depots.clone();
            stats.apply(snapshot, Resimulation::Identical, &FakeUnits::standard());
        }
        let mut events: Vec<_> = stats
            .as_of(u32::MAX)
            .events()
            .map(|event| (event.kind, event.subject, event.frame / SECOND))
            .collect();
        events.reverse();
        events
    }

    #[test]
    fn a_side_sees_every_tile_any_of_its_players_does() {
        // Four tiles: hidden from everyone, seen by player 0 alone, by player 1 alone, by both.
        let vision = MapVision::read(&[0xff, 0xfe, 0xfd, 0xfc]);
        assert_eq!(vision.seen_by(0b01), 0.5);
        assert_eq!(vision.seen_by(0b10), 0.5);
        assert_eq!(vision.seen_by(0b11), 0.75);
        assert_eq!(vision.seen_by(0b100), 0.0);
        assert_eq!(MapVision::read(&[]).seen_by(0b1), 0.0);
    }

    #[test]
    fn samples_are_taken_once_a_second() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=10 * SECOND + 5);
        assert_eq!(stats.rows.len(), 10);
        assert!(stats.rows.iter().all(|row| row.frame % SECOND == 0));
    }

    #[test]
    fn each_sample_carries_on_what_its_player_mined_and_lost_lately() {
        // Player 0 gathers ten of each resource a second, fifteen in minerals with gas at half,
        // and owns and banks none of it, so all of it counts as lost too. Each second's fifteen
        // is spread over the second, so on average worth the mean of 0.5^age over it.
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=2 * MINUTE);
        assert_eq!(
            stats.rows[0].players[0].recent,
            advantage::Recent::default()
        );
        let second = advantage::minutes(SECOND);
        let worth = 0.5f32.powf(second);
        let spread = (1.0 - worth) / (second * std::f32::consts::LN_2);
        let expected = stats.rows[1..]
            .iter()
            .fold(0.0f32, |held, _| held * worth + 15.0 * spread);
        let last = stats.rows.last().unwrap().players[0].recent;
        assert!(
            (last.mined - expected).abs() < 1e-2,
            "{last:?} against {expected}"
        );
        assert!(
            (last.lost - expected).abs() < 1e-2,
            "{last:?} against {expected}"
        );
        assert_eq!(
            stats.rows.last().unwrap().players[1].recent,
            advantage::Recent::default()
        );
    }

    #[test]
    fn each_sample_reads_where_each_players_army_stands() {
        let game = |frame| {
            let mut snapshot = snapshot(frame);
            let piece = |player, unit_id: UnitId, tile, supply| advantage::Piece {
                player,
                unit_id: unit_id.0,
                completed: true,
                airborne: false,
                tile,
                supply,
                in_bunker: false,
            };
            snapshot.pieces = vec![
                piece(1, unit::COMMAND_CENTER, (50, 50), 0),
                piece(0, unit::ZERGLING, (55, 50), 1),
                piece(0, unit::ZERGLING, (70, 50), 1),
            ];
            snapshot
        };
        let mut stats = GameStats::new();
        play(&mut stats, 1..=2 * SECOND, Resimulation::Identical, game);
        let row = stats.rows.last().unwrap();
        assert_eq!(row.players[0].armies.near_bases, 1);
        assert_eq!(
            row.players.map(|sample| sample.armies),
            advantage::armies::<MAX_PLAYERS>(&game(row.frame).pieces)
        );
    }

    #[test]
    fn an_opening_logs_each_structure_once_on_the_first_sample_that_shows_it_as_its_kind() {
        let building = |unique_id, player, unit_id, (x, y)| RosterUnit {
            unique_id,
            player,
            unit_id,
            completed: true,
            x,
            y,
        };
        let game = |frame: u32| {
            let mut snapshot = snapshot(frame);
            snapshot.roster = vec![
                building(1, 0, unit::HATCHERY, (1000, 1000)),
                building(2, 1, unit::COMMAND_CENTER, (3000, 3000)),
            ];
            if frame >= 10 * SECOND {
                snapshot
                    .roster
                    .push(building(3, 0, unit::SPAWNING_POOL, (1100, 1000)));
            }
            if frame >= 20 * SECOND {
                snapshot.morphs.push(Morph {
                    player: 0,
                    unique_id: 1,
                    from: unit::HATCHERY,
                    into: unit::LAIR,
                });
            }
            snapshot
        };
        let mut stats = GameStats::new();
        play(&mut stats, 1..=30 * SECOND, Resimulation::Identical, game);
        let logged: Vec<_> = stats
            .openings
            .iter()
            .map(|seen| {
                let started = seen.started;
                (
                    seen.unique_id,
                    started.unit_id,
                    started.frame,
                    started.tile,
                    seen.at_start,
                )
            })
            .collect();
        assert_eq!(
            logged,
            [
                (1, unit::HATCHERY.0, SECOND, (31, 31), true),
                (2, unit::COMMAND_CENTER.0, SECOND, (93, 93), true),
                (3, unit::SPAWNING_POOL.0, 10 * SECOND, (34, 31), false),
                (1, unit::LAIR.0, 20 * SECOND, (31, 31), false),
            ]
        );
        // Simulated again from fifteen seconds, the Lair is forgotten and seen again.
        play(
            &mut stats,
            15 * SECOND..=30 * SECOND,
            Resimulation::MayDiffer,
            game,
        );
        assert_eq!(stats.openings.len(), 4);
        assert_eq!(stats.openings[3].started.frame, 20 * SECOND);
    }

    #[test]
    fn a_structure_once_in_sight_stays_scouted_until_a_rollback_replays_its_sighting() {
        let sighting = |unique_id, player, seen_by| Sighting {
            unique_id,
            player,
            seen_by,
        };
        // Player 1 has two structures: player 0 has the first in sight from ten seconds to twenty,
        // and the second from twenty-five on. Player 0's own is always in player 1's sight.
        let game = |frame: u32| {
            let mut snapshot = snapshot(frame);
            let first = u8::from((10 * SECOND..20 * SECOND).contains(&frame));
            let second = u8::from(frame >= 25 * SECOND);
            snapshot.sightings = vec![
                sighting(1, 0, 0b10),
                sighting(2, 1, first),
                sighting(3, 1, second),
            ];
            snapshot
        };
        let scouting = |stats: &GameStats, frame: u32, player: usize| {
            let row = stats.rows.iter().find(|row| row.frame == frame).unwrap();
            let sample = &row.players[player];
            (sample.structures_scouted, sample.structures_standing)
        };
        let mut stats = GameStats::new();
        play(&mut stats, 1..=30 * SECOND, Resimulation::MayDiffer, game);
        assert_eq!(scouting(&stats, 5 * SECOND, 0), (0, 2));
        assert_eq!(scouting(&stats, 15 * SECOND, 0), (1, 2));
        // Out of sight again, and still scouted.
        assert_eq!(scouting(&stats, 22 * SECOND, 0), (1, 2));
        assert_eq!(scouting(&stats, 30 * SECOND, 0), (2, 2));
        assert_eq!(scouting(&stats, 30 * SECOND, 1), (1, 1));
        let players = [(0, RaceView::Zerg), (1, RaceView::Terran)];
        let row = stats
            .rows
            .iter()
            .find(|row| row.frame == 15 * SECOND)
            .unwrap();
        assert_eq!(
            sides_at(row, players, [0.0; 2]).map(|side| side.scouted),
            [0.5, 1.0]
        );

        // Simulated again from eight seconds, the first structure never in sight: its sighting at
        // ten seconds is forgotten.
        let never_first = |frame: u32| {
            let mut snapshot = game(frame);
            snapshot.sightings[1].seen_by = 0;
            snapshot
        };
        play(
            &mut stats,
            8 * SECOND..=30 * SECOND,
            Resimulation::MayDiffer,
            never_first,
        );
        assert_eq!(scouting(&stats, 15 * SECOND, 0), (0, 2));
        assert_eq!(scouting(&stats, 30 * SECOND, 0), (1, 2));
    }

    #[test]
    fn a_side_with_none_of_the_other_s_structures_standing_has_seen_them_all() {
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=5 * SECOND,
            Resimulation::MayDiffer,
            snapshot,
        );
        let row = stats.rows.last().unwrap();
        let sample = &row.players[0];
        assert_eq!(
            (sample.structures_scouted, sample.structures_standing),
            (0, 0)
        );
        let players = [(0, RaceView::Zerg), (1, RaceView::Terran)];
        assert_eq!(
            sides_at(row, players, [0.0; 2]).map(|side| side.scouted),
            [1.0, 1.0]
        );
    }

    #[test]
    fn income_is_a_rate_over_the_last_minute() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=5 * MINUTE);
        assert_eq!(stats.as_of(5 * MINUTE).income_per_minute(0), (600, 600));
    }

    #[test]
    fn a_game_shorter_than_the_window_is_quoted_at_the_rate_it_is_running_at() {
        // Ten seconds in at ten a second is six hundred a minute, not the hundred gathered so far.
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=11 * SECOND);
        assert_eq!(stats.as_of(11 * SECOND).income_per_minute(0), (600, 600));
    }

    #[test]
    fn the_trend_is_this_minutes_income_against_the_last() {
        // Ten a second of each resource for three minutes, then fifteen.
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=4 * MINUTE,
            Resimulation::Identical,
            |frame| {
                let mut snapshot = snapshot(frame);
                let seconds = frame / SECOND;
                let gathered = seconds * 10 + seconds.saturating_sub(180) * 5;
                snapshot.players[0].gathered_minerals = gathered;
                snapshot.players[0].gathered_gas = gathered;
                snapshot
            },
        );
        // 1,800 a minute against 1,200 the minute before.
        assert_eq!(stats.as_of(4 * MINUTE).income_trend(0), Some(600));
    }

    #[test]
    fn a_steady_income_has_no_trend() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=4 * MINUTE);
        assert_eq!(stats.as_of(4 * MINUTE).income_trend(0), Some(0));
    }

    #[test]
    fn there_is_no_trend_before_two_minutes() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=2 * MINUTE);
        assert_eq!(stats.as_of(2 * MINUTE).income_trend(0), None);
    }

    #[test]
    fn a_game_with_nothing_in_it_yet_has_no_rate() {
        let stats = GameStats::new();
        let stats = stats.as_of(0);
        assert_eq!(stats.income_per_minute(0), (0, 0));
        assert!(stats.latest(0).is_none());
        assert!(stats.series(0, GraphSeries::Income, 64).is_empty());
    }

    #[test]
    fn a_series_is_thinned_to_the_points_asked_for_and_keeps_its_ends() {
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=500 * SECOND,
            Resimulation::Identical,
            a_worker_a_second,
        );
        let series = stats
            .as_of(500 * SECOND)
            .series(0, GraphSeries::Workers, 100);
        // The smallest spacing that fits leaves more than half the points asked for in use.
        assert!((51..=100).contains(&series.len()), "{}", series.len());
        assert_eq!(series.first(), Some(&1.0));
        assert_eq!(series.last(), Some(&500.0));
    }

    #[test]
    fn a_plotted_point_keeps_its_value_as_the_game_goes_on() {
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=301 * SECOND,
            Resimulation::Identical,
            a_worker_a_second,
        );
        let before = stats
            .as_of(300 * SECOND)
            .series(0, GraphSeries::Workers, 100);
        let after = stats
            .as_of(301 * SECOND)
            .series(0, GraphSeries::Workers, 100);
        // Every point but the one at the present is read again from the same moment a second on.
        let kept = before.len() - 1;
        assert!(kept > 50, "{kept}");
        assert_eq!(before[..kept], after[..kept]);
    }

    #[test]
    fn a_series_asked_for_a_point_a_sample_gets_every_sample() {
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=100 * SECOND,
            Resimulation::Identical,
            a_worker_a_second,
        );
        // The last sample falls on a step, so no point is held back for one between two steps.
        let series = stats
            .as_of(100 * SECOND)
            .series(0, GraphSeries::Workers, 100);
        assert_eq!(series.len(), 100);
    }

    #[test]
    fn a_line_that_outgrows_its_spacing_keeps_every_other_point() {
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=398 * SECOND,
            Resimulation::Identical,
            a_worker_a_second,
        );
        // A hundred points four seconds apart run out at 398 seconds, where they go to eight apart.
        let finer = stats
            .as_of(397 * SECOND)
            .series(0, GraphSeries::Workers, 100);
        let coarser = stats
            .as_of(398 * SECOND)
            .series(0, GraphSeries::Workers, 100);
        let (_, finer) = finer.split_last().expect("a plotted series");
        let (_, coarser) = coarser.split_last().expect("a plotted series");
        assert!(
            coarser.len() < finer.len(),
            "{} {}",
            coarser.len(),
            finer.len()
        );
        let every_other: Vec<f32> = finer.iter().step_by(2).copied().collect();
        assert_eq!(coarser, every_other);
    }

    #[test]
    fn the_last_point_is_read_where_the_present_falls_between_two_steps() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=396 * SECOND);
        // Under a hundred samples, every one of them is a point a whole step on from the last.
        assert_eq!(stats.as_of(50 * SECOND).graph_last_step(100), 1.0);
        // At 396 seconds the points are four seconds apart, from the first sample at one second, so
        // the last of them on that spacing is at 393 and the present comes three seconds on.
        assert_eq!(stats.as_of(396 * SECOND).graph_last_step(100), 0.75);
    }

    #[test]
    fn a_series_shorter_than_the_points_asked_for_is_left_whole() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=7 * SECOND);
        let series = stats.as_of(7 * SECOND).series(0, GraphSeries::Supply, 100);
        assert_eq!(series.len(), 7);
    }

    #[test]
    fn a_seek_back_shows_the_history_as_it_stood_then() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=15 * MINUTE);
        assert_eq!(event_frames(&stats.as_of(15 * MINUTE)), [10 * MINUTE]);
        // A keyframe at five minutes is restored, and the replay fast-forwards to six.
        replay(&mut stats, 5 * MINUTE + 1..=6 * MINUTE);
        let then = stats.as_of(6 * MINUTE);
        assert_eq!(then.rows.last().map(|row| row.frame), Some(6 * MINUTE));
        assert!(event_frames(&then).is_empty());
        assert_eq!(then.income_per_minute(0), (600, 600));
    }

    #[test]
    fn a_seek_forward_onto_history_already_taken_keeps_it_as_it_was() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=15 * MINUTE);
        replay(&mut stats, 5 * MINUTE + 1..=6 * MINUTE);
        // A keyframe at fourteen minutes is restored, past the barracks and eight minutes on from
        // the frame the seek started at.
        replay(&mut stats, 14 * MINUTE + 1..=14 * MINUTE + 30 * SECOND);
        let now = stats.as_of(14 * MINUTE + 30 * SECOND);
        assert_eq!(now.income_per_minute(0), (600, 600));
        assert_eq!(now.income_trend(0), Some(0));
        assert_eq!(event_frames(&now), [10 * MINUTE]);
        assert_eq!(stats.rows.len(), (15 * MINUTE / SECOND) as usize);
    }

    #[test]
    fn going_back_and_playing_on_records_nothing_twice() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=12 * MINUTE);
        replay(&mut stats, 9 * MINUTE + 1..=16 * MINUTE);
        assert_eq!(stats.rows.len(), (16 * MINUTE / SECOND) as usize);
        assert!(
            stats
                .rows
                .windows(2)
                .all(|pair| pair[0].frame < pair[1].frame)
        );
        assert_eq!(event_frames(&stats.as_of(16 * MINUTE)), [10 * MINUTE]);
    }

    #[test]
    fn rates_are_measured_over_the_time_actually_between_samples() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=5 * MINUTE);
        // Nothing is sampled between five and fifteen minutes, but the game went on gathering.
        replay(&mut stats, 15 * MINUTE..=15 * MINUTE + 10 * SECOND);
        let now = stats.as_of(15 * MINUTE + 10 * SECOND);
        assert_eq!(now.income_per_minute(0), (600, 600));
        // A minute ago and two minutes ago are both in the gap, so there are not two minutes to
        // tell apart.
        assert_eq!(now.income_trend(0), None);
        let income = now.series(0, GraphSeries::Income, 1000);
        assert!(income.iter().skip(1).all(|&value| value == 1200.0));
        // The barracks finished somewhere in the gap, which is no time to put it at.
        assert!(event_frames(&now).is_empty());
    }

    #[test]
    fn a_graph_spaces_its_points_by_game_time() {
        let workers = |count: u32| {
            move |frame: u32| {
                let mut snapshot = snapshot(frame);
                snapshot.completed_units[unit::SCV.0 as usize][0] = count;
                snapshot
            }
        };
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=10 * SECOND,
            Resimulation::Identical,
            workers(4),
        );
        play(
            &mut stats,
            100 * SECOND..=101 * SECOND,
            Resimulation::Identical,
            workers(9),
        );
        // Twelve samples, but most of the time they span is the gap after the tenth, which holds
        // the value it was left at until the last.
        let series = stats
            .as_of(101 * SECOND)
            .series(0, GraphSeries::Workers, 12);
        let (last, before) = series.split_last().expect("a plotted series");
        assert!(before.len() > 2, "{}", before.len());
        assert!(before.iter().all(|&value| value == 4.0), "{series:?}");
        assert_eq!(*last, 9.0);
    }

    #[test]
    fn a_long_game_keeps_its_start_at_less_detail() {
        let mut stats = GameStats::new();
        let seconds = MAX_SAMPLES as u32 + 100;
        replay(&mut stats, 1..=seconds * SECOND);
        assert!(stats.rows.len() <= MAX_SAMPLES);
        assert_eq!(stats.rows.first().map(|row| row.frame), Some(SECOND));
        assert_eq!(
            stats.rows.last().map(|row| row.frame),
            Some(seconds * SECOND)
        );
        let now = stats.as_of(seconds * SECOND);
        assert_eq!(now.income_per_minute(0), (600, 600));
        let income = now.series(0, GraphSeries::Income, 180);
        assert!(income.iter().skip(1).all(|&value| value == 1200.0));
    }

    #[test]
    fn a_rollback_replaces_what_it_simulates_again() {
        let barracks = |frame: u32| {
            let mut snapshot = snapshot(frame);
            snapshot.completed_units[unit::BARRACKS.0 as usize][0] = 1;
            snapshot
        };
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=10 * SECOND,
            Resimulation::MayDiffer,
            snapshot,
        );
        // First simulated with a barracks finishing at eleven seconds.
        play(
            &mut stats,
            10 * SECOND + 1..=12 * SECOND,
            Resimulation::MayDiffer,
            barracks,
        );
        assert_eq!(event_frames(&stats.as_of(12 * SECOND)), [11 * SECOND]);
        // Late input arrives, and the rollback goes back to a few frames past ten seconds and
        // steps on: the barracks finishes a second later this time.
        play(
            &mut stats,
            10 * SECOND + 3..=13 * SECOND,
            Resimulation::MayDiffer,
            |frame| match frame >= 12 * SECOND {
                true => barracks(frame),
                false => snapshot(frame),
            },
        );
        assert_eq!(event_frames(&stats.as_of(13 * SECOND)), [12 * SECOND]);
        assert_eq!(stats.rows.len(), 13);
        assert!(
            stats
                .rows
                .windows(2)
                .all(|pair| pair[0].frame < pair[1].frame)
        );
    }

    #[test]
    fn a_hatchery_reaching_lair_and_hive_is_reported_each_time() {
        let hatchery = depot(1, unit::HATCHERY, MAIN);
        let to_lair = DepotSite {
            completed: false,
            ..hatchery
        };
        let lair = depot(1, unit::LAIR, MAIN);
        let to_hive = DepotSite {
            completed: false,
            ..lair
        };
        let hive = depot(1, unit::HIVE, MAIN);
        let events = depot_events(&[
            vec![hatchery],
            vec![hatchery],
            vec![to_lair],
            vec![to_lair],
            vec![lair],
            vec![to_hive],
            vec![hive],
            vec![hive],
        ]);
        let completed = TimelineEventKind::BuildingCompleted;
        assert_eq!(
            events,
            [
                (completed, TimelineSubject::Unit(unit::LAIR), 5),
                (completed, TimelineSubject::Unit(unit::HIVE), 7),
            ]
        );
    }

    #[test]
    fn a_depot_in_the_air_is_not_a_base() {
        let landed = depot(1, unit::COMMAND_CENTER, MAIN);
        let flying = |x: i16| DepotSite {
            landed: false,
            x,
            ..landed
        };
        let mut samples = vec![vec![landed]];
        samples.extend((0..20).map(|step| vec![flying(MAIN.0 + step * 50)]));
        // Set down at the natural, lifted again, and set back down where it was.
        let at_natural = depot(1, unit::COMMAND_CENTER, NATURAL);
        samples.push(vec![at_natural]);
        samples.push(vec![DepotSite {
            landed: false,
            ..at_natural
        }]);
        samples.push(vec![at_natural]);
        assert_eq!(
            depot_events(&samples),
            [(
                TimelineEventKind::ExpansionTaken,
                TimelineSubject::Unit(unit::COMMAND_CENTER),
                22
            )]
        );
    }

    #[test]
    fn a_base_rebuilt_where_one_was_destroyed_is_taken_again() {
        let main = depot(1, unit::COMMAND_CENTER, MAIN);
        let natural = depot(2, unit::COMMAND_CENTER, NATURAL);
        let rebuilt = depot(3, unit::COMMAND_CENTER, NATURAL);
        let events = depot_events(&[
            vec![main],
            vec![main, natural],
            vec![main],
            vec![main, rebuilt],
        ]);
        let taken = TimelineEventKind::ExpansionTaken;
        let subject = TimelineSubject::Unit(unit::COMMAND_CENTER);
        assert_eq!(events, [(taken, subject, 2), (taken, subject, 4)]);
    }

    /// `count` events a second for `seconds` seconds, as samples would hand them over.
    fn keep_events_for(stats: &mut GameStats, seconds: u32, count: usize) {
        for second in 1..=seconds {
            let event = TimelineEvent {
                frame: second * SECOND,
                recorded: second * SECOND,
                player: 0,
                kind: TimelineEventKind::BuildingCompleted,
                significance: Significance::Notable,
                subject: TimelineSubject::Unit(unit::BARRACKS),
                position: None,
            };
            stats.keep_events(vec![event; count]);
        }
    }

    #[test]
    fn a_long_games_first_events_are_kept() {
        let mut stats = GameStats::new();
        keep_events_for(&mut stats, 100, 10);
        let frames = event_frames(&stats.as_of(u32::MAX));
        assert_eq!(frames.len(), 1000);
        assert_eq!(frames.first(), Some(&SECOND));
    }

    #[test]
    fn past_the_bound_the_oldest_events_go_first() {
        let mut stats = GameStats::new();
        let per_second = 100;
        let seconds = (MAX_EVENTS as u32).div_ceil(per_second as u32) + 10;
        keep_events_for(&mut stats, seconds, per_second);
        let frames = event_frames(&stats.as_of(u32::MAX));
        assert_eq!(frames.len(), MAX_EVENTS);
        assert_eq!(frames.last(), Some(&(seconds * SECOND)));
        assert!(frames[0] > SECOND);
    }

    #[test]
    fn a_sample_moves_the_samples_stamp_and_only_an_event_moves_the_events_stamp() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=10 * MINUTE - SECOND);
        let before = stats.as_of(u32::MAX);
        let (samples, events) = (before.samples_stamp(), before.events_stamp());
        replay(&mut stats, 10 * MINUTE - SECOND + 1..=10 * MINUTE - 1);
        assert_eq!(stats.as_of(u32::MAX).samples_stamp(), samples);
        replay(&mut stats, 10 * MINUTE..=10 * MINUTE);
        let barracks = stats.as_of(u32::MAX);
        assert_ne!(barracks.samples_stamp(), samples);
        assert_ne!(barracks.events_stamp(), events);
        let (samples, events) = (barracks.samples_stamp(), barracks.events_stamp());
        replay(&mut stats, 10 * MINUTE + 1..=10 * MINUTE + SECOND);
        let after = stats.as_of(u32::MAX);
        assert_ne!(after.samples_stamp(), samples);
        assert_eq!(after.events_stamp(), events);
    }

    #[test]
    fn a_seek_back_moves_the_stamps_without_a_sample() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=15 * MINUTE);
        let now = stats.as_of(15 * MINUTE);
        let then = stats.as_of(5 * MINUTE);
        assert_ne!(then.samples_stamp(), now.samples_stamp());
        assert_ne!(then.events_stamp(), now.events_stamp());
        // Simulating frames already sampled again records nothing, so it changes nothing.
        let (samples, events) = (then.samples_stamp(), then.events_stamp());
        replay(&mut stats, 5 * MINUTE + 1..=6 * MINUTE);
        assert_eq!(stats.as_of(5 * MINUTE).samples_stamp(), samples);
        assert_eq!(stats.as_of(5 * MINUTE).events_stamp(), events);
    }

    #[test]
    fn a_rollback_moves_the_events_stamp_even_where_it_ends_up_as_long() {
        let barracks_at = |second: u32| {
            move |frame: u32| {
                let mut snapshot = snapshot(frame);
                if frame >= second * SECOND {
                    snapshot.completed_units[unit::BARRACKS.0 as usize][0] = 1;
                }
                snapshot
            }
        };
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=12 * SECOND,
            Resimulation::MayDiffer,
            barracks_at(11),
        );
        let events = stats.as_of(u32::MAX).events_stamp();
        play(
            &mut stats,
            10 * SECOND + 3..=12 * SECOND,
            Resimulation::MayDiffer,
            barracks_at(12),
        );
        assert_ne!(stats.as_of(u32::MAX).events_stamp(), events);
    }

    #[test]
    fn a_game_forgotten_never_repeats_a_stamp_from_before() {
        let mut stats = GameStats::new();
        replay(&mut stats, 1..=3 * SECOND);
        let before = stats.as_of(u32::MAX);
        let (samples, events) = (before.samples_stamp(), before.events_stamp());
        stats.clear();
        let cleared = stats.as_of(u32::MAX);
        assert_ne!(cleared.samples_stamp(), samples);
        assert_ne!(cleared.events_stamp(), events);
        replay(&mut stats, 1..=3 * SECOND);
        assert_ne!(stats.as_of(u32::MAX).samples_stamp(), samples);
    }

    #[test]
    fn an_army_is_worth_what_was_spent_on_it() {
        let mut snapshot = snapshot(SECOND);
        snapshot.completed_units[unit::ZERGLING.0 as usize][0] = 2;
        snapshot.completed_units[unit::SCOURGE.0 as usize][0] = 1;
        snapshot.completed_units[unit::LURKER.0 as usize][0] = 1;
        snapshot.existing_units[unit::LURKER.0 as usize][0] = 1;
        snapshot.completed_units[unit::DRONE.0 as usize][0] = 4;
        let samples = player_samples(&snapshot, &FakeUnits::standard());
        // 50 for the pair, 12.5/37.5 for one scourge, 125/125 for the lurker, rounded down once.
        assert_eq!((samples[0].army_minerals, samples[0].army_gas), (187, 162));
        assert_eq!(samples[0].workers, 4);
    }

    /// One of `player`'s units, finished and standing at the same spot as every other.
    fn standing(unique_id: u32, player: u8, unit_id: UnitId) -> RosterUnit {
        RosterUnit {
            unique_id,
            player,
            unit_id,
            completed: true,
            x: 100,
            y: 200,
        }
    }

    #[test]
    fn a_player_owns_what_they_built_what_is_hatching_and_what_they_researched() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        let mut start = snapshot(SECOND);
        start.research.tech_researched[0][3] = true;
        stats.apply(start, Resimulation::Identical, &units);
        let mut later = snapshot(2 * SECOND);
        // The technology the game began with is not paid for again; the other one, and both
        // levels of the upgrade (one done, one underway), are.
        later.research.tech_researched[0][3] = true;
        later.research.tech_researched[0][5] = true;
        later.research.upgrade_level[0][1] = 1;
        later.research.upgrade_in_progress[0][1] = true;
        later.roster = vec![
            standing(1, 0, unit::SPAWNING_POOL),
            standing(2, 0, unit::EGG),
        ];
        later.morphs = vec![Morph {
            player: 0,
            unique_id: 2,
            from: unit::EGG,
            into: unit::ZERGLING,
        }];
        later.players[0].bank_minerals = 75;
        stats.apply(later, Resimulation::Identical, &units);
        let sample = *stats.as_of(u32::MAX).latest(0).expect("sampled");
        // A pool and its drone 250, a pair of zerglings 50, the technology 100/100, the upgrade's
        // two levels 100/100 and 150/150.
        assert_eq!((sample.owned_minerals, sample.owned_gas), (650, 350));
        assert_eq!((sample.bank_minerals, sample.bank_gas), (75, 0));
    }

    /// Player `player`'s owned minerals and gas as `stats` last sampled them.
    fn owned(stats: &GameStats, player: u8) -> (u32, u32) {
        let sample = stats
            .as_of(u32::MAX)
            .latest(player)
            .copied()
            .expect("sampled");
        (sample.owned_minerals, sample.owned_gas)
    }

    #[test]
    fn queued_units_are_owned_and_a_nydus_pair_was_bought_once() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        let mut game = snapshot(SECOND);
        game.roster = vec![
            standing(1, 0, unit::BARRACKS),
            standing(2, 0, unit::MARINE),
            standing(3, 1, unit::NYDUS_CANAL),
            standing(4, 1, unit::NYDUS_CANAL),
        ];
        // Two more Marines queued behind the one in training.
        game.queued = vec![
            Queued {
                player: 0,
                trainer: 1,
                unit_id: unit::MARINE,
            };
            2
        ];
        game.nydus_exits = vec![4];
        stats.apply(game, Resimulation::Identical, &units);
        assert_eq!(owned(&stats, 0), (150 + 3 * 50, 0));
        // A canal and its drone, once for the pair.
        assert_eq!(owned(&stats, 1), (150 + 50, 0));
    }

    #[test]
    fn a_zergling_stepping_out_of_its_egg_is_the_whole_pair_until_the_second_is_made() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        let mut game = snapshot(SECOND);
        let mut hatching = standing(1, 0, unit::ZERGLING);
        hatching.completed = false;
        game.roster = vec![hatching];
        stats.apply(game, Resimulation::Identical, &units);
        assert_eq!(owned(&stats, 0), (50, 0));
        let mut game = snapshot(2 * SECOND);
        game.roster = vec![
            standing(1, 0, unit::ZERGLING),
            standing(2, 0, unit::ZERGLING),
        ];
        stats.apply(game, Resimulation::Identical, &units);
        assert_eq!(owned(&stats, 0), (50, 0));
    }

    #[test]
    fn a_unit_taken_by_mind_control_counts_for_nobody_from_then_on() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        // A Barracks each, and a Marine owned by `owner`, or dead.
        let game = |frame: u32, owner: Option<u8>| {
            let mut snapshot = snapshot(frame);
            snapshot.roster = vec![
                standing(1, 0, unit::BARRACKS),
                standing(2, 1, unit::BARRACKS),
            ];
            if let Some(owner) = owner {
                snapshot.roster.push(standing(7, owner, unit::MARINE));
            }
            snapshot
        };
        stats.apply(game(SECOND, Some(1)), Resimulation::Identical, &units);
        assert_eq!((owned(&stats, 0), owned(&stats, 1)), ((150, 0), (200, 0)));
        // Player 0 takes the Marine: player 1 has lost it, player 0 has gained nothing.
        stats.apply(game(2 * SECOND, Some(0)), Resimulation::Identical, &units);
        assert_eq!((owned(&stats, 0), owned(&stats, 1)), ((150, 0), (150, 0)));
        // It dies under player 0, who loses nothing for it.
        stats.apply(game(3 * SECOND, None), Resimulation::Identical, &units);
        assert_eq!((owned(&stats, 0), owned(&stats, 1)), ((150, 0), (150, 0)));
    }

    /// Two terrans, a command center, a barracks and four SCVs each, and player 0 a marine ahead and,
    /// as in [`snapshot`], alone in having gathered anything.
    fn two_terrans_a_marine_apart(frame: u32) -> GameSnapshot {
        let mut snapshot = snapshot(frame);
        for player in 0..2u8 {
            let base = u32::from(player) * 100;
            snapshot
                .roster
                .push(standing(base, player, unit::COMMAND_CENTER));
            snapshot
                .roster
                .push(standing(base + 1, player, unit::BARRACKS));
            for worker in 0..4 {
                snapshot
                    .roster
                    .push(standing(base + 10 + worker, player, unit::SCV));
            }
        }
        snapshot.roster.push(standing(50, 0, unit::MARINE));
        snapshot.roster.sort_unstable_by_key(|unit| unit.unique_id);
        snapshot
    }

    #[test]
    fn a_lead_is_blank_until_the_reading_begins() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        for frame in (0..=6 * MINUTE).step_by(SECOND as usize) {
            stats.apply(
                two_terrans_a_marine_apart(frame),
                Resimulation::Identical,
                &units,
            );
        }
        let players = [(0, RaceView::Terran), (1, RaceView::Terran)];
        let lead = stats.as_of(u32::MAX).advantage_series(players, 1000);
        assert!(lead.first().unwrap().is_nan());
        assert!(*lead.last().unwrap() > 0.0, "{lead:?}");
        assert!(
            stats
                .as_of(u32::MAX)
                .series(0, GraphSeries::Advantage, 1000)
                .is_empty()
        );
    }

    #[test]
    fn a_lead_holds_at_its_last_reading_once_a_player_is_out() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        // Player 1 leaves at seven minutes, and the game takes away everything they had.
        let left = 7 * MINUTE;
        let game = |frame: u32| {
            let mut snapshot = two_terrans_a_marine_apart(frame);
            if frame >= left {
                snapshot.players[1].out = true;
                snapshot.roster.retain(|unit| unit.player != 1);
            }
            snapshot
        };
        for frame in (0..=8 * MINUTE).step_by(SECOND as usize) {
            stats.apply(game(frame), Resimulation::Identical, &units);
        }
        let players = [(0, RaceView::Terran), (1, RaceView::Terran)];
        // Fewer samples than points, so every one is read: one a second from the first.
        let lead = stats.as_of(u32::MAX).advantage_series(players, 1000);
        let leave = (left / SECOND) as usize;
        let last = lead[leave - 1];
        assert!(last.is_finite(), "{lead:?}");
        assert!(lead[leave..].iter().all(|&held| held == last), "{lead:?}");
        // A replay seeked back to before the leave reads the game as it was then.
        let before = stats.as_of(left - SECOND).advantage_series(players, 1000);
        assert_eq!(before.len(), leave);
        assert!(
            before
                .iter()
                .zip(&lead)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn a_slot_that_never_owned_anything_was_not_played_from() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        // Player 2 is an observer's slot: nothing owned and no supply at any sample.
        for frame in (0..=MINUTE).step_by(SECOND as usize) {
            stats.apply(
                two_terrans_a_marine_apart(frame),
                Resimulation::Identical,
                &units,
            );
        }
        let stats = stats.as_of(u32::MAX);
        assert!(stats.fielded(0) && stats.fielded(1));
        assert!(!stats.fielded(2));
    }

    #[test]
    fn minerals_left_go_to_the_player_whose_working_town_hall_is_nearest() {
        let field = |x: i16, y: i16| MineralField {
            x,
            y,
            minerals: 1000,
        };
        let hall = |unique_id: u32, player: u8, (x, y): (i16, i16), landed: bool| DepotSite {
            player,
            landed,
            ..depot(unique_id, unit::COMMAND_CENTER, (x, y))
        };
        let mut game = snapshot(10 * MINUTE);
        game.depots = vec![
            hall(1, 0, (1000, 1000), true),
            hall(2, 1, (1400, 1000), true),
            // Lifted off over player 0's mineral line, which it can't mine from in the air.
            hall(3, 1, (1000, 1100), false),
        ];
        game.mineral_fields = vec![
            field(1100, 1000),
            // Within reach of both, and nearer player 1's.
            field(1250, 1000),
            // 257 pixels from player 0's hall, under the lifted one.
            field(1000, 1257),
            // 258 pixels: out of reach.
            field(1000, 1258),
            // Nearest the lifted hall; the nearest landed one, player 0's, is out of reach.
            field(700, 1300),
        ];
        let left = minerals_left_by_player(&game);
        assert_eq!(left[..2], [2000, 1000]);
        assert!(left[2..].iter().all(|&minerals| minerals == 0));
        // And each player's sample of that moment holds theirs.
        let mut stats = GameStats::new();
        stats.apply(game, Resimulation::Identical, &FakeUnits::standard());
        let sampled = |player: u8| {
            stats
                .as_of(u32::MAX)
                .latest(player)
                .copied()
                .expect("sampled")
                .minerals_left
        };
        assert_eq!((sampled(0), sampled(1)), (2000, 1000));
    }

    #[test]
    fn a_terran_with_more_left_to_mine_is_ahead_from_eight_minutes() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        // Two terrans alike in everything but the fields at their halls, player 0's the fuller.
        let game = |frame: u32| {
            let mut snapshot = snapshot(frame);
            // [`snapshot`] gives player 0 alone an income; player 1 mines the same.
            snapshot.players[1].gathered_minerals = snapshot.players[0].gathered_minerals;
            snapshot.players[1].gathered_gas = snapshot.players[0].gathered_gas;
            for player in 0..2u8 {
                let base = u32::from(player) * 100;
                let hall = (1000 + 2000 * i16::from(player), 1000);
                snapshot
                    .roster
                    .push(standing(base, player, unit::COMMAND_CENTER));
                snapshot
                    .roster
                    .push(standing(base + 1, player, unit::BARRACKS));
                for worker in 0..4 {
                    snapshot
                        .roster
                        .push(standing(base + 10 + worker, player, unit::SCV));
                }
                snapshot.depots.push(DepotSite {
                    player,
                    ..depot(base, unit::COMMAND_CENTER, hall)
                });
                for field in 0..8 {
                    snapshot.mineral_fields.push(MineralField {
                        x: hall.0 - 200,
                        y: hall.1 - 100 + 25 * field,
                        minerals: if player == 0 { 1500 } else { 500 },
                    });
                }
            }
            snapshot.roster.sort_unstable_by_key(|unit| unit.unique_id);
            snapshot
        };
        let last = 12 * MINUTE;
        for frame in (0..=last).step_by(SECOND as usize) {
            stats.apply(game(frame), Resimulation::Identical, &units);
        }
        let players = [(0, RaceView::Terran), (1, RaceView::Terran)];
        let rows = (last / SECOND + 1) as usize;
        let richer = stats.as_of(u32::MAX).advantage_series(players, rows);
        assert_eq!(richer.len(), rows);
        // One point a sample, so point `i` is frame `i * SECOND`.
        let minutes = |point: usize| advantage::minutes(point as u32 * SECOND);
        for (point, &lead) in richer.iter().enumerate() {
            if minutes(point) <= 8.0 && !lead.is_nan() {
                assert_eq!(lead, 0.0, "at {} minutes", minutes(point));
            }
        }
        assert!(*richer.last().unwrap() > 0.0, "{richer:?}");
        // And by a real margin: past a 55% chance, as the same row's log odds read it.
        let last = stats.as_of(u32::MAX).rows.last().unwrap();
        let [first, second] = sides_at(last, players, opening_values(&stats.openings, players));
        let log_odds = advantage::log_odds(advantage::minutes(last.frame), first, second).unwrap();
        assert!(log_odds > (55f32 / 45.0).ln(), "{log_odds}");
    }

    #[test]
    fn a_terran_with_more_finished_army_supply_on_the_same_score_is_ahead_of_another() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        // Two terrans alike in what they own and the supply they use, each with four Marines:
        // player 0's finished, player 1's still in training, which are not army yet.
        let game = |frame: u32| {
            let mut snapshot = snapshot(frame);
            for player in 0..2u8 {
                let base = u32::from(player) * 100;
                snapshot
                    .roster
                    .push(standing(base, player, unit::COMMAND_CENTER));
                snapshot
                    .roster
                    .push(standing(base + 1, player, unit::BARRACKS));
                for worker in 0..4 {
                    snapshot
                        .roster
                        .push(standing(base + 10 + worker, player, unit::SCV));
                }
                for marine in 0..4 {
                    snapshot.roster.push(RosterUnit {
                        completed: player == 0,
                        ..standing(base + 20 + marine, player, unit::MARINE)
                    });
                }
                snapshot.players[usize::from(player)].supply_used = 8;
            }
            let (scv, marine) = (unit::SCV.0 as usize, unit::MARINE.0 as usize);
            for player in 0..2 {
                snapshot.completed_units[scv][player] = 4;
                snapshot.existing_units[scv][player] = 4;
                snapshot.existing_units[marine][player] = 4;
            }
            snapshot.completed_units[marine][0] = 4;
            snapshot.roster.sort_unstable_by_key(|unit| unit.unique_id);
            snapshot
        };
        let last = 6 * MINUTE;
        for frame in (0..=last).step_by(SECOND as usize) {
            stats.apply(game(frame), Resimulation::Identical, &units);
        }
        let players = [(0, RaceView::Terran), (1, RaceView::Terran)];
        let rows = (last / SECOND + 1) as usize;
        let armed = stats.as_of(u32::MAX).advantage_series(players, rows);
        assert_eq!(armed.len(), rows);
        // One point a sample, so point `i` is frame `i * SECOND`.
        let minutes = |point: usize| advantage::minutes(point as u32 * SECOND);
        for (point, &lead) in armed.iter().enumerate() {
            if minutes(point) < 5.0 {
                assert!(lead.is_nan(), "at {} minutes", minutes(point));
            } else {
                assert!(lead > 0.0, "{lead} at {} minutes", minutes(point));
            }
        }
    }

    /// Player 0's army value in `snapshot`.
    fn army_value(snapshot: &GameSnapshot) -> u32 {
        player_samples(snapshot, &FakeUnits::standard())[0].army_value()
    }

    #[test]
    fn an_army_keeps_its_value_through_a_morph() {
        // The game counts a lurker egg, and a lurker stepping out of it, as existing but not
        // completed, and takes the hydralisk out of its completed count as the morph starts.
        let mut hydralisk = snapshot(SECOND);
        hydralisk.completed_units[unit::HYDRALISK.0 as usize][0] = 1;
        hydralisk.existing_units[unit::HYDRALISK.0 as usize][0] = 1;
        let mut egg = snapshot(SECOND);
        egg.existing_units[unit::LURKER_EGG.0 as usize][0] = 1;
        let mut stepping_out = snapshot(SECOND);
        stepping_out.existing_units[unit::LURKER.0 as usize][0] = 1;
        let mut lurker = snapshot(SECOND);
        lurker.completed_units[unit::LURKER.0 as usize][0] = 1;
        lurker.existing_units[unit::LURKER.0 as usize][0] = 1;
        assert_eq!(army_value(&hydralisk), 100);
        assert_eq!(army_value(&egg), 100);
        assert_eq!(army_value(&stepping_out), 250);
        assert_eq!(army_value(&lurker), 250);
    }

    #[test]
    fn a_unit_still_being_built_is_not_yet_in_the_army() {
        let mut snapshot = snapshot(SECOND);
        snapshot.completed_units[unit::MUTALISK.0 as usize][0] = 1;
        snapshot.existing_units[unit::MUTALISK.0 as usize][0] = 3;
        snapshot.existing_units[unit::COCOON.0 as usize][0] = 1;
        // One mutalisk finished and one in a cocoon. The two still hatching from larva join the army
        // once they are finished, like anything being built.
        assert_eq!(army_value(&snapshot), 400);
    }

    #[test]
    fn a_group_is_named_by_the_most_of_what_is_in_it() {
        let zealots = (unit::ZEALOT, 8, 100);
        let dragoons = (unit::DRAGOON, 4, 175);
        assert_eq!(
            group_composition(&[dragoons, zealots]),
            Some((unit::ZEALOT, Some(unit::DRAGOON)))
        );
    }

    #[test]
    fn two_kinds_tied_on_units_are_separated_by_what_they_cost() {
        let marines = (unit::MARINE, 4, 50);
        let tanks = (unit::SIEGE_TANK_TANK, 4, 250);
        assert_eq!(
            group_composition(&[marines, tanks]),
            Some((unit::SIEGE_TANK_TANK, Some(unit::MARINE)))
        );
    }

    #[test]
    fn a_kind_too_small_a_share_of_a_group_is_a_stray_rather_than_a_mix() {
        // Two of twelve is under the share a second kind has to hold; three of twelve is exactly
        // it.
        let strays = [(unit::ZEALOT, 10, 100), (unit::HIGH_TEMPLAR, 2, 200)];
        assert_eq!(group_composition(&strays), Some((unit::ZEALOT, None)));
        let mix = [(unit::ZEALOT, 9, 100), (unit::HIGH_TEMPLAR, 3, 200)];
        assert_eq!(
            group_composition(&mix),
            Some((unit::ZEALOT, Some(unit::HIGH_TEMPLAR)))
        );
    }

    #[test]
    fn a_group_of_one_kind_has_nothing_to_pair_it_with() {
        assert_eq!(
            group_composition(&[(unit::MUTALISK, 12, 150)]),
            Some((unit::MUTALISK, None))
        );
        assert_eq!(group_composition(&[]), None);
    }

    /// A map of one tile that player 0 can see when `seen` and nobody can otherwise.
    fn with_vision(mut snapshot: GameSnapshot, seen: bool) -> GameSnapshot {
        let hidden_from = if seen { 0xfe } else { 0xff };
        snapshot.vision = Some(MapVision::read(&[hidden_from]));
        snapshot
    }

    #[test]
    fn playing_on_keeps_the_current_state_fresh_enough() {
        let mut stats = GameStats::new();
        play(
            &mut stats,
            0..=10 * SECOND,
            Resimulation::Identical,
            snapshot,
        );
        for frame in 10 * SECOND..11 * SECOND {
            assert!(!stats.current_state_stale(frame), "{frame}");
        }
    }

    /// A seek that lands and stays paused has nothing stepped to read the game again, so what is
    /// read as the game stands now must be read again for the frame it landed on.
    #[test]
    fn a_seek_leaves_the_current_state_to_be_read_again() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        play(
            &mut stats,
            0..=10 * SECOND,
            Resimulation::Identical,
            |frame| with_vision(snapshot(frame), true),
        );
        assert_eq!(stats.as_of(10 * SECOND).vision().unwrap().seen_by(1), 1.0);
        // Back to a keyframe and on a little way, then paused.
        let landed = 2 * SECOND + 5;
        assert!(stats.current_state_stale(landed));
        stats.refresh_current_state(with_vision(snapshot(landed), false), &units);
        assert!(!stats.current_state_stale(landed));
        assert_eq!(stats.as_of(landed).vision().unwrap().seen_by(1), 0.0);
        // A forward jump past the sampling cadence is as stale.
        assert!(stats.current_state_stale(landed + SECOND));
    }

    /// Player 0 with a dozen marines on key 1.
    fn marines_on_key_1(frame: u32) -> GameSnapshot {
        let mut snapshot = snapshot(frame);
        snapshot.players[0].control_groups[1] = Some(vec![(unit::MARINE, 12)]);
        snapshot
    }

    /// Steps `stats` through `frames` of [`marines_on_key_1`] with player 0 using key 1 on each of
    /// `used_at`, which the command hook records before the frame is sampled.
    fn play_using_key_1(
        stats: &mut GameStats,
        frames: std::ops::RangeInclusive<u32>,
        resimulation: Resimulation,
        used_at: &[u32],
    ) {
        let units = FakeUnits::standard();
        for frame in frames {
            if used_at.contains(&frame) {
                stats.number_key_used(0, 1, frame);
            }
            stats.step(frame, resimulation, &units, || marines_on_key_1(frame));
        }
    }

    fn key_1_stale(stats: &GameStats, frame: u32) -> bool {
        let as_of = stats.as_of(frame);
        let group = as_of.control_groups(0).iter().find(|group| group.key == 1);
        group.expect("key 1 holds the marines").stale
    }

    /// A key is only pointed out once a minute has gone by without it being used.
    #[test]
    fn a_key_goes_stale_a_minute_after_it_was_last_used() {
        let mut stats = GameStats::new();
        let used_at = [10 * SECOND + 3];
        play_using_key_1(&mut stats, 0..=MINUTE, Resimulation::Identical, &used_at);
        assert!(!key_1_stale(&stats, MINUTE));
        let on = MINUTE + 1..=MINUTE + 11 * SECOND;
        play_using_key_1(&mut stats, on, Resimulation::Identical, &used_at);
        assert!(key_1_stale(&stats, MINUTE + 11 * SECOND));
    }

    /// A replay that seeks back shows a key as the frame it landed on had it, without the uses
    /// after that frame, and playing on from there replays the same commands.
    #[test]
    fn a_seek_back_dates_a_key_by_its_uses_before_the_frame_landed_on() {
        let units = FakeUnits::standard();
        let mut stats = GameStats::new();
        let used_at = [10 * SECOND, 2 * MINUTE + 10 * SECOND];
        play_using_key_1(
            &mut stats,
            0..=3 * MINUTE,
            Resimulation::Identical,
            &used_at,
        );
        assert!(!key_1_stale(&stats, 3 * MINUTE));
        let landed = 90 * SECOND + 5;
        stats.refresh_current_state(marines_on_key_1(landed), &units);
        assert!(key_1_stale(&stats, landed));
        play_using_key_1(
            &mut stats,
            landed..=3 * MINUTE,
            Resimulation::Identical,
            &used_at,
        );
        assert!(!key_1_stale(&stats, 3 * MINUTE));
    }

    /// A key pressed again within a sample interval is dated by the earlier press, so a key spammed
    /// for a whole game still fits in what is kept.
    #[test]
    fn presses_within_one_interval_keep_the_first() {
        let mut stats = GameStats::new();
        for frame in [100, 101, 110, 100 + SECOND - 1, 100 + 2 * SECOND] {
            stats.number_key_used(0, 1, frame);
        }
        assert_eq!(stats.key_uses[0][1], [100, 100 + 2 * SECOND]);
        // A turn that arrives late lands just before a use already kept, and dates it.
        stats.number_key_used(0, 1, 100 + 2 * SECOND - 10);
        assert_eq!(stats.key_uses[0][1], [100, 100 + 2 * SECOND - 10]);
    }

    /// A rollback steps frames again to run turns that arrived late, so the uses on the frames it
    /// steps over stay, and a use on a frame it steps again is recorded once.
    #[test]
    fn a_rollback_keeps_the_key_uses_it_steps_over() {
        let mut stats = GameStats::new();
        let used_at = [30 * SECOND, MINUTE + 30 * SECOND];
        play_using_key_1(
            &mut stats,
            0..=2 * MINUTE,
            Resimulation::Identical,
            &used_at,
        );
        let again = MINUTE + 29 * SECOND..=2 * MINUTE;
        play_using_key_1(&mut stats, again, Resimulation::MayDiffer, &used_at);
        assert!(!key_1_stale(&stats, 2 * MINUTE));
        assert_eq!(stats.key_uses[0][1], used_at);
    }

    /// A game with one marine alive until `dies_at`, and a probe that never dies.
    fn marine_dying_at(dies_at: u32) -> impl Fn(u32) -> GameSnapshot {
        move |frame| {
            let mut snapshot = snapshot(frame);
            let unit = |unique_id, unit_id| RosterUnit {
                unique_id,
                player: 0,
                unit_id,
                completed: true,
                x: 100,
                y: 200,
            };
            if frame < dies_at {
                snapshot.roster.push(unit(4, unit::MARINE));
            }
            snapshot.roster.push(unit(9, unit::PROBE));
            snapshot
        }
    }

    fn death_frames(stats: &GameStats) -> Vec<(u32, UnitId)> {
        stats
            .deaths
            .iter()
            .map(|death| (death.frame, death.unit_id))
            .collect()
    }

    #[test]
    fn a_death_is_found_once_by_the_sample_that_sees_it_gone() {
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=20 * SECOND,
            Resimulation::Identical,
            marine_dying_at(10 * SECOND + 5),
        );
        assert_eq!(death_frames(&stats), [(11 * SECOND, unit::MARINE)]);
        // A replay seeking back over it and playing on finds nothing new.
        play(
            &mut stats,
            5 * SECOND..=20 * SECOND,
            Resimulation::Identical,
            marine_dying_at(10 * SECOND + 5),
        );
        assert_eq!(death_frames(&stats), [(11 * SECOND, unit::MARINE)]);
    }

    /// A rollback that simulates a death again at another moment moves it rather than adding one.
    #[test]
    fn a_rollback_moves_a_death_it_simulates_again() {
        let mut stats = GameStats::new();
        play(
            &mut stats,
            1..=12 * SECOND,
            Resimulation::MayDiffer,
            marine_dying_at(10 * SECOND + 5),
        );
        assert_eq!(death_frames(&stats), [(11 * SECOND, unit::MARINE)]);
        // Inputs arrive that keep the marine alive a second longer.
        play(
            &mut stats,
            10 * SECOND + 10..=14 * SECOND,
            Resimulation::MayDiffer,
            marine_dying_at(11 * SECOND + 5),
        );
        assert_eq!(death_frames(&stats), [(12 * SECOND, unit::MARINE)]);
    }

    /// A game where player 0's thirty hydralisks all die at `dies_at`, to player 1's marine
    /// standing among them.
    fn hydralisks_dying_at(dies_at: u32) -> impl Fn(u32) -> GameSnapshot {
        move |frame| {
            let mut snapshot = snapshot(frame);
            snapshot.roster.push(RosterUnit {
                unique_id: 1,
                player: 1,
                unit_id: unit::MARINE,
                completed: true,
                x: 520,
                y: 500,
            });
            let alive = frame < dies_at;
            if alive {
                snapshot.roster.extend((0..30).map(|index| RosterUnit {
                    unique_id: 100 + index,
                    player: 0,
                    unit_id: unit::HYDRALISK,
                    completed: true,
                    x: 500,
                    y: 500,
                }));
                snapshot.completed_units[unit::HYDRALISK.0 as usize][0] = 30;
            } else {
                snapshot.players[1].kills_score = 3000;
            }
            snapshot
        }
    }

    fn fights(stats: &GameStats) -> Vec<(u32, TimelineEventKind)> {
        stats
            .events
            .iter()
            .filter(|event| !event.kind.names_its_subject())
            .map(|event| (event.frame, event.kind))
            .collect()
    }

    #[test]
    fn a_fight_is_put_at_its_start_once_and_seeking_back_finds_it_again_only_once() {
        let game = hydralisks_dying_at(10 * SECOND + 5);
        let mut stats = GameStats::new();
        play(&mut stats, 1..=30 * SECOND, Resimulation::Identical, &game);
        let won = TimelineEventKind::FightWon {
            degree: FightDegree::Decisive,
            lost: 0,
            killed: 3000,
        };
        assert_eq!(fights(&stats), [(11 * SECOND, won)]);
        play(
            &mut stats,
            5 * SECOND..=30 * SECOND,
            Resimulation::Identical,
            &game,
        );
        assert_eq!(fights(&stats), [(11 * SECOND, won)]);
    }

    /// A rollback that takes the sample that judged a fight again judges it again, rather than
    /// keeping the first verdict alongside the second.
    #[test]
    fn a_rollback_over_the_sample_that_judged_a_fight_judges_it_once() {
        let game = hydralisks_dying_at(10 * SECOND + 5);
        let mut first_pass = GameStats::new();
        play(
            &mut first_pass,
            1..=30 * SECOND,
            Resimulation::MayDiffer,
            &game,
        );
        let judged = first_pass
            .events
            .last()
            .map(|event| event.recorded)
            .unwrap();
        assert!(judged > 11 * SECOND);
        // A rollback reaches back a few frames, from just past the sample that judged the fight.
        let mut stats = GameStats::new();
        play(&mut stats, 1..=judged + 5, Resimulation::MayDiffer, &game);
        play(
            &mut stats,
            judged - SECOND / 2..=30 * SECOND,
            Resimulation::MayDiffer,
            &game,
        );
        assert_eq!(
            fights(&stats),
            [(
                11 * SECOND,
                TimelineEventKind::FightWon {
                    degree: FightDegree::Decisive,
                    lost: 0,
                    killed: 3000
                }
            )]
        );
    }
}
