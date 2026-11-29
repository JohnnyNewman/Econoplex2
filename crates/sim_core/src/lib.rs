//! Econoplex simulation core.
//!
//! Every unit is an economic agent whose skills, mind, physique and state are
//! vectors in [`store::AgentStore`]. A year is twelve simulated days, one per
//! month ([`calendar`]); each is cut into economy steps, and one step runs the
//! [`SimTick`] schedule, the whole economy included (see [`systems`] for the
//! pipeline). The core is headless: the CLI runs it directly, the clients run
//! it at their game speed.

pub mod battle;
pub mod calendar;
pub mod coin;
pub mod components;
pub mod config;
pub mod db;
pub mod decision;
pub mod env;
pub mod explain;
pub mod farming;
pub mod goal;
pub mod goods;
pub mod governor;
pub mod granary;
pub mod knowledge;
pub mod ladder;
pub mod layout;
pub mod ledger;
pub mod metrics;
pub mod models;
pub mod names;
pub mod parley;
pub mod policy;
pub mod profile;
pub mod save;
pub mod siege;
pub mod spoilage;
pub mod start;
pub mod store;
pub mod systems;
pub mod terrain;
pub mod trust;
pub mod war_finance;
pub mod world;

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{ScheduleLabel, SingleThreadedExecutor};
use std::hash::Hash;
use std::path::{Path, PathBuf};

pub mod consumption;
pub mod firms;
pub mod history;
pub mod price_index;
pub mod pricing;
pub mod view;
pub mod walls;
pub mod worldgen;
pub use coin::Coin;
pub use config::{ModelParams, Scenario};
pub use db::Db;
pub use store::AgentStore;
pub use world::{SimClock, Towns};

/// The schedule that advances the simulation by one economy step (a slice of
/// a simulated day): the clock, the weather, then [`EconomyStep`].
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct SimTick;

/// One economy step: work, production, market, eating, decisions, migration,
/// military and governors, for the step's slice of the month.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct EconomyStep;

/// Adds both schedules to `world`: run [`SimTick`] once per step.
pub fn add_schedules(world: &mut World) {
    world.add_schedule(build_schedule());
    world.add_schedule(build_economy_schedule());
}

/// Runs the rest of the current simulated day (every step up to its last).
pub fn run_day(world: &mut World) {
    loop {
        world.run_schedule(SimTick);
        if world.resource::<SimClock>().day_done() {
            break;
        }
    }
}

/// Build the step schedule. Systems run single-threaded in a fixed order so the
/// simulation is reproducible from its seed; the heavy loops are written over
/// flat arrays and can be parallelized internally later.
pub fn build_schedule() -> Schedule {
    let mut schedule = Schedule::new(SimTick);
    schedule.set_executor(SingleThreadedExecutor::new());
    schedule.add_systems(
        (
            crate::env::advance,
            crate::env::update,
            crate::env::run_economy,
        )
            .chain(),
    );
    schedule
}

/// Build the economy schedule (one step of economy). Systems run single-threaded
/// in a fixed order so the simulation is reproducible from its seed. Records
/// and year-end checks run on the first step of each simulated day (a month).
pub fn build_economy_schedule() -> Schedule {
    use systems::*;
    let mut schedule = Schedule::new(EconomyStep);
    schedule.set_executor(SingleThreadedExecutor::new());
    schedule.add_systems(
        (
            (
                profile::start,
                policy::apply_orders,
                needs::sense,
                profile::mark::<0>,
                decide::decide,
                profile::mark::<1>,
                work::assign,
                profile::mark::<2>,
                work::produce,
                profile::mark::<3>,
                work::learn,
                profile::mark::<4>,
                social::socialize,
                profile::mark::<5>,
                body::body,
                profile::mark::<6>,
            )
                .chain(),
            (
                market::settle,
                profile::mark::<7>,
                organize::organize,
                profile::mark::<8>,
                military::military,
                crate::war_finance::finance,
                crate::parley::pay_dues,
                crate::walls::upkeep.run_if(env::day_start),
                profile::mark::<9>,
                migrate::migrate,
                profile::mark::<10>,
                life::lifecycle,
                profile::mark::<11>,
                ledger::close_day,
                metrics::record.run_if(env::day_done),
                history::record.run_if(env::day_start),
                goal::evaluate.run_if(env::day_done),
                governor::govern,
                profile::mark::<12>,
            )
                .chain(),
        )
            .chain(),
    );
    schedule
}

/// Where content and config live.
#[derive(Debug, Clone)]
pub struct AssetPaths {
    pub content: PathBuf,
    pub models: PathBuf,
    pub scenario: PathBuf,
}

impl AssetPaths {
    pub fn from_root(root: &Path) -> Self {
        AssetPaths {
            content: root.join("content"),
            models: root.join("config/models.ron"),
            scenario: root.join("config/scenario.ron"),
        }
    }

    /// Find an `assets` folder in the working directory or one of its parents,
    /// falling back to the repository's own assets.
    pub fn discover() -> Self {
        let mut dir = std::env::current_dir().ok();
        while let Some(d) = dir {
            let candidate = d.join("assets");
            if candidate.join("config/models.ron").exists() {
                return Self::from_root(&candidate);
            }
            dir = d.parent().map(Path::to_path_buf);
        }
        Self::from_root(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
    }
}

/// Reads a preset: a RON list of `(path, value)` overrides of models.ron, as
/// `--set path=value` takes them (see `assets/config/presets`).
pub fn read_preset(path: &Path) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read preset {}: {e}", path.display()))?;
    let sets: Vec<(String, String)> =
        ron::from_str(&text).map_err(|e| format!("cannot parse preset {}: {e}", path.display()))?;
    Ok(sets)
}

pub fn load(paths: &AssetPaths) -> Result<(Db, ModelParams, Scenario), Box<dyn std::error::Error>> {
    load_with(paths, &[])
}

/// Like [`load`], with `(dotted.path, value)` overrides applied to the model
/// parameters, e.g. `("military.tribute_share", "0.3")`.
pub fn load_with(
    paths: &AssetPaths,
    overrides: &[(String, String)],
) -> Result<(Db, ModelParams, Scenario), Box<dyn std::error::Error>> {
    let content = sim_data::Content::load_dir(&paths.content)?;
    let mut text = std::fs::read_to_string(&paths.models)
        .map_err(|e| format!("cannot read {}: {e}", paths.models.display()))?;
    for (path, value) in overrides {
        text = config::set_ron_field(&text, path, value)?;
    }
    let params: ModelParams = ron::from_str(&text)
        .map_err(|e| format!("cannot parse {}: {e}", paths.models.display()))?;
    params.validate()?;
    let scenario: Scenario = config::load_ron(&paths.scenario)?;
    let db = Db::build(
        content,
        params.embedding.ancestor_decay,
        &params.embedding.method,
        params.embedding.dims,
    );
    Ok((db, params, scenario))
}

/// A self-contained headless simulation: an ECS world plus its tick schedule.
pub struct Simulation {
    pub world: World,
    pub schedule: Schedule,
}

impl Simulation {
    pub fn new(db: Db, params: ModelParams, scenario: &Scenario) -> Self {
        let mut world = World::new();
        world::setup(&mut world, db, params, scenario);
        world.add_schedule(build_economy_schedule());
        Simulation {
            world,
            schedule: build_schedule(),
        }
    }

    pub fn from_paths(paths: &AssetPaths) -> Result<Self, Box<dyn std::error::Error>> {
        let (db, params, scenario) = load(paths)?;
        Ok(Self::new(db, params, &scenario))
    }

    /// Load a saved game. Content comes from `paths`; parameters and scenario
    /// come from the save.
    pub fn load_save(save: &Path, paths: &AssetPaths) -> Result<Self, Box<dyn std::error::Error>> {
        let file = save::read_file(save)?;
        let content = sim_data::Content::load_dir(&paths.content)?;
        Self::from_save(file, content)
    }

    pub fn from_save(
        file: save::SaveFile,
        content: sim_data::Content,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut world = World::new();
        save::restore(&mut world, file, content)?;
        world.add_schedule(build_economy_schedule());
        Ok(Simulation {
            world,
            schedule: build_schedule(),
        })
    }

    /// Write the full simulation state to `path` (RON).
    pub fn save(&self, path: &Path) -> Result<(), String> {
        save::save_to_file(&self.world, path)
    }

    /// Runs the rest of the current simulated day: every step up to and
    /// including the day's last (one whole day from a day boundary).
    pub fn step(&mut self) {
        loop {
            self.step_tick();
            if self.world.resource::<SimClock>().day_done() {
                break;
            }
        }
    }

    /// Runs one economy step (a slice of a simulated day: the hours and the
    /// weather move on and the whole economy runs).
    pub fn step_tick(&mut self) {
        self.schedule.run(&mut self.world);
    }

    /// Days started so far.
    pub fn tick(&self) -> u64 {
        self.world.resource::<SimClock>().tick
    }

    /// Queue a text order (see [`policy::Order::parse`]) for the next step.
    pub fn order(&mut self, text: &str) -> Result<(), String> {
        let order = policy::Order::parse_with(
            text,
            self.world.resource::<Db>(),
            self.world.resource::<Towns>(),
            &self.world.resource::<world::Params>().war_finance.companies,
        )?;
        self.world
            .resource_mut::<policy::OrderQueue>()
            .pending
            .push(order);
        Ok(())
    }

    pub fn state_hash(&self) -> u64 {
        state_hash(&self.world)
    }
}

/// Hash of the full simulation state: everything a save file holds, so that
/// whatever is worth saving also counts for determinism checks.
pub fn state_hash(world: &World) -> u64 {
    save::state_hash(world)
}
