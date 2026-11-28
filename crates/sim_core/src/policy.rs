//! Player levers: town policies set by orders.
//!
//! A player (or a script, or later a network peer) never touches the world
//! directly: it queues [`Order`]s, and the first system of each tick applies them
//! in queue order. Orders are plain data, logged with the tick they took effect,
//! so a game can be replayed or kept in lockstep from its order log.
//!
//! The levers:
//! - **Subsidy**: the treasury pays a share of a product's base price on top of the
//!   market price to whoever makes it, and keeps buying it up to a larger stock,
//!   so more people choose that work.
//! - **School**: children of school age learn one skill domain from the town's
//!   best teacher, who is paid a fee per pupil and day from the treasury.
//! - **Immigration**: closed borders turn migrants away; encouraged immigration
//!   adds to the town's appeal and pays newcomers a settlement grant.
//! - **Guild charter**: a chartered guild's masters teach faster.
//! - **Guild secrets**: a guild keeps its recipe-skills to itself: they pass on
//!   the job and at school only between members of the town's guild of that
//!   domain (`knowledge.rs`).
//! - **Army**: the share of adults kept under arms, and whether the squad raids on
//!   its own judgment or only defends; a raid order sends it against a chosen town.
//! - **Doctrine**: how the town's squads fight on their own judgment
//!   (cautious, balanced or aggressive) and what they do to enemies who run
//!   (kill, capture or let go), in every battle it fights; a live battle
//!   starts from it as its squads' stances.
//! - **Mercenaries and war bonds**: hire a company from the pool, let the
//!   last one go, or borrow from the town's residents (`war_finance.rs`).
//! - **Construction**: a commissioned building is paid for at full price whatever
//!   the market thinks, and goes up where the order placed it.

use crate::db::Db;
use crate::world::{SimClock, Towns};
use bevy_ecs::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Immigration {
    #[default]
    Open,
    Closed,
    Encouraged,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct School {
    pub domain: u32,
    /// Most pupils taught per day.
    pub seats: u32,
}

/// Emergency food imports (see `market.imports`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Imports {
    /// No emergency imports (caravans still trade as usual).
    #[default]
    Off,
    /// Buy food from neighbours every trade round.
    On,
    /// Buy food from neighbours while the town is short of it.
    Auto,
}

/// Whether the town strikes coin (see `Policy::mint_wanted`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Minting {
    /// Build a mint and strike coin while the treasury runs low.
    #[default]
    Auto,
    /// Strike coin whenever the mint has workers and metal.
    On,
    /// Never strike coin (and don't build a mint unless ordered).
    Off,
}

/// Who decides when the squad marches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum War {
    /// The squad raids whenever it sees a good chance (the AI towns).
    #[default]
    Auto,
    /// The squad only marches when ordered to.
    Defend,
}

/// A building the town has ordered, and where to put it (`None`: the next free spot).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Commission {
    pub building: u32,
    pub pos: Option<(f32, f32)>,
}

/// A town's policy. Every town starts with no subsidies, no school, open borders
/// and no charters.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Policy {
    /// Extra share of market value paid per unit made, by product.
    pub subsidy: Vec<f32>,
    pub school: Option<School>,
    pub immigration: Immigration,
    /// Chartered guilds, by skill domain.
    pub charters: Vec<bool>,
    /// Guilds that keep their recipe-skills secret, by skill domain.
    #[serde(default)]
    pub secrets: Vec<bool>,
    /// Share of adults under arms; `None` keeps the default from `models.ron`.
    pub army_share: Option<f32>,
    pub war: War,
    /// How the town's squads fight in its battles (`battle::Doctrine`).
    pub doctrine: crate::battle::Doctrine,
    /// A raid ordered against this town, launched as soon as the squad can march.
    pub raid_order: Option<u16>,
    /// What its raids do at a walled town: storm it, besiege it, go home,
    /// or choose (`siege.rs`).
    #[serde(default)]
    pub siege: crate::siege::Stance,
    /// The garrison of a besieged town sallies at the next day (`sally`).
    #[serde(default)]
    pub sally: bool,
    /// Buildings ordered and not yet built, in order.
    pub commissions: Vec<Commission>,
    #[serde(default)]
    pub minting: Minting,
    /// Yearly wealth tax on savings above the allowance; `None` keeps models.ron's.
    #[serde(default)]
    pub wealth_tax: Option<f32>,
    /// Share of every wage the treasury takes back as income tax.
    #[serde(default)]
    pub income_tax: f32,
    /// Share of workshops' payouts taken as profit tax; `None` keeps models.ron's.
    #[serde(default)]
    pub profit_tax: Option<f32>,
    /// Share of value added the town market pays its makers as wages; `None` keeps
    /// models.ron's.
    #[serde(default)]
    pub wage_share: Option<f32>,
    /// Share of the treasury above its reserve paid out to residents per year;
    /// `None` keeps models.ron's.
    #[serde(default)]
    pub public_spending: Option<f32>,
    /// Goods the government has ordered, as (product, still to deliver). An order
    /// raises the town's target stock, so the good's price, and its makers' pay,
    /// rise until it is delivered; delivered goods go to public use.
    #[serde(default)]
    pub procurement: Vec<(u32, f32)>,
    /// Emergency food imports from neighbouring towns.
    #[serde(default)]
    pub food_imports: Imports,
    /// Days of its people's food the granary aims to hold (`granary.rs`).
    #[serde(default)]
    pub granary_days: f32,
    /// Hold the inputs of food chains (seed grain, flour) back from eating and
    /// other trades.
    #[serde(default)]
    pub food_reserve: bool,
    /// Stock targets: (product, units) the town keeps in its stores, out of the
    /// market (`granary.rs`); for tools and weapons, unissued in its armory.
    #[serde(default)]
    pub stockpile: Vec<(u32, f32)>,
    /// Build a wall round the town and keep it mended (`walls.rs`).
    pub walls: bool,
}

impl Policy {
    /// Units of good `p` the town means to keep in its stores (0: none).
    pub fn stockpiled(&self, p: usize) -> f32 {
        self.stockpile
            .iter()
            .find(|s| s.0 as usize == p)
            .map_or(0.0, |s| s.1)
    }

    /// Amount of `product` the government still waits for.
    pub fn ordered(&self, product: usize) -> f32 {
        self.procurement
            .iter()
            .filter(|o| o.0 as usize == product)
            .map(|o| o.1)
            .fold(0.0, |a, b| a + b)
    }
}

impl Policy {
    pub fn new(products: usize, domains: usize) -> Self {
        Policy {
            subsidy: vec![0.0; products],
            school: None,
            immigration: Immigration::Open,
            charters: vec![false; domains],
            secrets: vec![false; domains],
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Order {
    Subsidy {
        town: u16,
        product: u32,
        share: f32,
    },
    School {
        town: u16,
        school: Option<School>,
    },
    Immigration {
        town: u16,
        policy: Immigration,
    },
    Charter {
        town: u16,
        domain: u32,
        on: bool,
    },
    Secrets {
        town: u16,
        domain: u32,
        on: bool,
    },
    Army {
        town: u16,
        share: Option<f32>,
    },
    War {
        town: u16,
        war: War,
    },
    Doctrine {
        town: u16,
        doctrine: crate::battle::Doctrine,
    },
    Raid {
        town: u16,
        target: u16,
    },
    /// What the town's raids do at a walled town (`siege.rs`).
    Siege {
        town: u16,
        stance: crate::siege::Stance,
    },
    /// The garrison of the besieged town sallies.
    Sally {
        town: u16,
    },
    Build {
        town: u16,
        building: u32,
        pos: Option<(f32, f32)>,
    },
    Mint {
        town: u16,
        minting: Minting,
    },
    /// `None` returns to the default rate from models.ron.
    Tax {
        town: u16,
        tax: Tax,
        rate: Option<f32>,
    },
    Wages {
        town: u16,
        share: Option<f32>,
    },
    Spending {
        town: u16,
        rate: Option<f32>,
    },
    /// Order `amount` more of a good (0 cancels the town's order for it).
    Procure {
        town: u16,
        product: u32,
        amount: f32,
    },
    /// Emergency food imports: buy food from neighbours, on credit if broke.
    Imports {
        town: u16,
        imports: Imports,
    },
    /// Days of its people's food the town's granary aims to hold (0: none).
    Granary {
        town: u16,
        days: f32,
    },
    /// Hold seed grain and flour back from eating and other trades.
    Reserve {
        town: u16,
        on: bool,
    },
    /// Build a wall round the town and keep it mended, or stop.
    Walls {
        town: u16,
        on: bool,
    },
    /// Keep `amount` units of a good in the town's stores (0 drops the target).
    Stockpile {
        town: u16,
        product: u32,
        amount: f32,
    },
    /// Lend `amount` of treasury coin to one of the town's firms (index into
    /// `Db::firm_keys`), at a yearly `rate`, repaid over `days` (needs
    /// `market.firms: Workshops`).
    Loan {
        town: u16,
        firm: u32,
        amount: f32,
        rate: f32,
        days: u32,
    },
    /// Hire a mercenary company (`war_finance.companies`; `None`: the first
    /// free one).
    Hire {
        town: u16,
        company: Option<u16>,
    },
    /// Let the last company hired go.
    Dismiss {
        town: u16,
    },
    /// Borrow `amount` from the town's residents in war bonds, at a yearly
    /// `rate` over `days` (`None`: the governors' defaults).
    Bonds {
        town: u16,
        amount: f32,
        rate: Option<f32>,
        days: Option<f32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tax {
    Wealth,
    Income,
    /// The share of workshops' payouts the treasury takes (with
    /// `market.firms: Workshops`).
    Profit,
}

impl Order {
    pub fn town(&self) -> u16 {
        match *self {
            Order::Subsidy { town, .. }
            | Order::School { town, .. }
            | Order::Immigration { town, .. }
            | Order::Charter { town, .. }
            | Order::Secrets { town, .. }
            | Order::Army { town, .. }
            | Order::War { town, .. }
            | Order::Doctrine { town, .. }
            | Order::Raid { town, .. }
            | Order::Siege { town, .. }
            | Order::Sally { town }
            | Order::Build { town, .. }
            | Order::Mint { town, .. }
            | Order::Tax { town, .. }
            | Order::Wages { town, .. }
            | Order::Spending { town, .. }
            | Order::Procure { town, .. }
            | Order::Loan { town, .. }
            | Order::Imports { town, .. }
            | Order::Granary { town, .. }
            | Order::Reserve { town, .. }
            | Order::Stockpile { town, .. }
            | Order::Walls { town, .. }
            | Order::Hire { town, .. }
            | Order::Dismiss { town }
            | Order::Bonds { town, .. } => town,
        }
    }

    /// Parse a text order, as typed in the CLI or a script:
    ///
    /// ```text
    /// subsidy <town> <product> <share>       e.g. subsidy Greenvale bread 0.3
    /// school <town> <domain> <seats>         school <town> off
    /// immigration <town> open|closed|encouraged
    /// charter <town> <domain> on|off
    /// secrets <town> <domain> on|off
    /// army <town> <share>|auto               e.g. army Greenvale 0.1
    /// war <town> auto|defend
    /// doctrine <town> cautious|balanced|aggressive kill|capture|letgo [lead|stay]
    /// raid <town> <target>
    /// siege <town> auto|starve|storm|leave  what its raids do at a walled town
    /// sally <town>                          the besieged town's garrison sallies
    /// build <town> <building> [<x> <y>]
    /// mint <town> auto|on|off
    /// tax <town> wealth|income|profit <rate>|auto  e.g. tax Greenvale income 0.1
    /// wages <town> <share>|auto             e.g. wages Greenvale 0.6
    /// spending <town> <rate>|auto           e.g. spending Greenvale 4
    /// procure <town> <product> <amount>     e.g. procure Greenvale cloth 50 (0 cancels)
    /// imports <town> on|off|auto            emergency food imports from neighbours
    /// walls <town> on|off                   build a wall round the town and mend it
    /// loan <town> <firm> <amount> <rate> <days>  e.g. loan Ironhold smithy 100 0.1 240
    ///   (a firm is named by its building, nature site or guild domain)
    /// hire <town> [<company>]                e.g. hire Greenvale grey (a mercenary company)
    /// dismiss <town>                         let the last company hired go
    /// bonds <town> <amount> [<rate> <days>]  e.g. bonds Greenvale 500 0.08 720 (war bonds)
    /// ```
    pub fn parse(text: &str, db: &Db, towns: &Towns) -> Result<Order, String> {
        Self::parse_with(text, db, towns, &[])
    }

    /// `parse`, naming mercenary companies from `companies` (`hire`).
    pub fn parse_with(
        text: &str,
        db: &Db,
        towns: &Towns,
        companies: &[crate::war_finance::CompanyDef],
    ) -> Result<Order, String> {
        let w: Vec<&str> = text.split_whitespace().collect();
        let town = |name: &str| {
            towns
                .0
                .iter()
                .position(|t| t.name.eq_ignore_ascii_case(name))
                .map(|t| t as u16)
                .ok_or_else(|| format!("no town `{name}`"))
        };
        let domain = |name: &str| {
            db.content
                .domain(name)
                .ok_or_else(|| format!("no skill domain `{name}`"))
        };
        let number = |s: &str| {
            s.parse::<f32>()
                .map_err(|_| format!("`{s}` is not a number"))
        };
        match w.as_slice() {
            ["subsidy", t, p, share] => Ok(Order::Subsidy {
                town: town(t)?,
                product: db
                    .content
                    .product(p)
                    .ok_or_else(|| format!("no product `{p}`"))?,
                share: number(share)?,
            }),
            ["school", t, "off"] => Ok(Order::School {
                town: town(t)?,
                school: None,
            }),
            ["school", t, d, seats] => Ok(Order::School {
                town: town(t)?,
                school: Some(School {
                    domain: domain(d)?,
                    seats: number(seats)?.max(0.0) as u32,
                }),
            }),
            ["immigration", t, p] => Ok(Order::Immigration {
                town: town(t)?,
                policy: match *p {
                    "open" => Immigration::Open,
                    "closed" => Immigration::Closed,
                    "encouraged" => Immigration::Encouraged,
                    other => {
                        return Err(format!(
                            "immigration is open, closed or encouraged, not `{other}`"
                        ))
                    }
                },
            }),
            ["charter", t, d, on @ ("on" | "off")] => Ok(Order::Charter {
                town: town(t)?,
                domain: domain(d)?,
                on: *on == "on",
            }),
            ["secrets", t, d, on @ ("on" | "off")] => Ok(Order::Secrets {
                town: town(t)?,
                domain: domain(d)?,
                on: *on == "on",
            }),
            ["army", t, "auto"] => Ok(Order::Army {
                town: town(t)?,
                share: None,
            }),
            ["army", t, share] => Ok(Order::Army {
                town: town(t)?,
                share: Some(number(share)?),
            }),
            ["war", t, w @ ("auto" | "defend")] => Ok(Order::War {
                town: town(t)?,
                war: if *w == "auto" { War::Auto } else { War::Defend },
            }),
            ["doctrine", t, posture, prisoners, lead @ ..] => Ok(Order::Doctrine {
                town: town(t)?,
                doctrine: crate::battle::Doctrine {
                    posture: match posture.to_ascii_lowercase().as_str() {
                        "cautious" => crate::battle::Posture::Cautious,
                        "balanced" => crate::battle::Posture::Balanced,
                        "aggressive" => crate::battle::Posture::Aggressive,
                        _ => {
                            return Err(format!(
                                "a doctrine is cautious, balanced or aggressive, not `{posture}`"
                            ))
                        }
                    },
                    prisoners: match prisoners.to_ascii_lowercase().as_str() {
                        "kill" => crate::battle::Pursuit::Kill,
                        "capture" => crate::battle::Pursuit::Capture,
                        "letgo" => crate::battle::Pursuit::LetGo,
                        _ => {
                            return Err(format!(
                                "prisoners are kill, capture or letgo, not `{prisoners}`"
                            ))
                        }
                    },
                    ruler_leads: match lead {
                        [] => false,
                        [l] if l.eq_ignore_ascii_case("lead") => true,
                        [l] if l.eq_ignore_ascii_case("stay") => false,
                        _ => {
                            return Err(format!(
                                "the ruler is lead or stay, not `{}`",
                                lead.join(" ")
                            ))
                        }
                    },
                },
            }),
            ["tax", t, kind @ ("wealth" | "income" | "profit"), rate] => Ok(Order::Tax {
                town: town(t)?,
                tax: match *kind {
                    "wealth" => Tax::Wealth,
                    "income" => Tax::Income,
                    _ => Tax::Profit,
                },
                rate: match *rate {
                    "auto" => None,
                    r => Some(number(r)?),
                },
            }),
            ["wages", t, share] => Ok(Order::Wages {
                town: town(t)?,
                share: match *share {
                    "auto" => None,
                    s => Some(number(s)?),
                },
            }),
            ["spending", t, rate] => Ok(Order::Spending {
                town: town(t)?,
                rate: match *rate {
                    "auto" => None,
                    r => Some(number(r)?),
                },
            }),
            ["stockpile", t, p, amount] => Ok(Order::Stockpile {
                town: town(t)?,
                product: db
                    .content
                    .product(p)
                    .filter(|&i| {
                        db.category(i) != sim_data::Category::Building && db.coin[i as usize] == 0.0
                    })
                    .ok_or_else(|| format!("no good `{p}` to stockpile"))?,
                amount: number(amount)?.max(0.0),
            }),
            ["reserve", t, m @ ("on" | "off")] => Ok(Order::Reserve {
                town: town(t)?,
                on: *m == "on",
            }),
            ["granary", t, days] => Ok(Order::Granary {
                town: town(t)?,
                days: number(days)?.max(0.0),
            }),
            ["procure", t, p, amount] => Ok(Order::Procure {
                town: town(t)?,
                product: db
                    .content
                    .product(p)
                    .filter(|&i| {
                        db.category(i) != sim_data::Category::Building && db.coin[i as usize] == 0.0
                    })
                    .ok_or_else(|| format!("no good `{p}` to order"))?,
                amount: number(amount)?.max(0.0),
            }),
            ["walls", t, m @ ("on" | "off")] => Ok(Order::Walls {
                town: town(t)?,
                on: *m == "on",
            }),
            ["imports", t, m @ ("on" | "off" | "auto")] => Ok(Order::Imports {
                town: town(t)?,
                imports: match *m {
                    "on" => Imports::On,
                    "auto" => Imports::Auto,
                    _ => Imports::Off,
                },
            }),
            ["loan", t, f, amount, rate, days] => Ok(Order::Loan {
                town: town(t)?,
                firm: db
                    .firm_keys
                    .iter()
                    .position(|&k| crate::firms::firm_name(db, k).eq_ignore_ascii_case(f))
                    .ok_or_else(|| format!("no firm `{f}`"))? as u32,
                amount: number(amount)?.max(0.0),
                rate: number(rate)?.max(0.0),
                days: number(days)?.max(1.0) as u32,
            }),
            ["mint", t, m @ ("auto" | "on" | "off")] => Ok(Order::Mint {
                town: town(t)?,
                minting: match *m {
                    "on" => Minting::On,
                    "off" => Minting::Off,
                    _ => Minting::Auto,
                },
            }),
            ["hire", t] => Ok(Order::Hire {
                town: town(t)?,
                company: None,
            }),
            ["hire", t, c] => Ok(Order::Hire {
                town: town(t)?,
                company: Some(
                    companies
                        .iter()
                        .position(|d| d.id.eq_ignore_ascii_case(c))
                        .ok_or_else(|| format!("no mercenary company `{c}`"))?
                        as u16,
                ),
            }),
            ["dismiss", t] => Ok(Order::Dismiss { town: town(t)? }),
            ["bonds", t, amount, rest @ ..] if rest.is_empty() || rest.len() == 2 => {
                let (rate, days) = match rest {
                    [r, d] => (Some(number(r)?.max(0.0)), Some(number(d)?.max(1.0))),
                    _ => (None, None),
                };
                Ok(Order::Bonds {
                    town: town(t)?,
                    amount: number(amount)?.max(0.0),
                    rate,
                    days,
                })
            }
            ["siege", t, s] => Ok(Order::Siege {
                town: town(t)?,
                stance: crate::siege::Stance::parse(s)
                    .ok_or_else(|| format!("siege stance `{s}`: auto, starve, storm or leave"))?,
            }),
            ["sally", t] => Ok(Order::Sally { town: town(t)? }),
            ["raid", t, target] => Ok(Order::Raid {
                town: town(t)?,
                target: town(target)?,
            }),
            ["build", t, b, rest @ ..] if rest.is_empty() || rest.len() == 2 => {
                let building = db
                    .content
                    .product(b)
                    .filter(|&p| db.category(p) == sim_data::Category::Building)
                    .ok_or_else(|| format!("no building `{b}`"))?;
                let pos = match rest {
                    [x, y] => Some((number(x)?, number(y)?)),
                    _ => None,
                };
                Ok(Order::Build {
                    town: town(t)?,
                    building,
                    pos,
                })
            }
            _ => Err(format!("cannot read order `{text}`")),
        }
    }
}

/// Orders waiting for the next tick, and every order applied so far.
#[derive(Resource, Default, serde::Serialize, serde::Deserialize)]
pub struct OrderQueue {
    pub pending: Vec<Order>,
    pub log: Vec<(u64, Order)>,
}

/// The town the player governs, if any (from the scenario).
#[derive(Resource, Default)]
pub struct PlayerTown(pub Option<u16>);

/// First system of the tick: apply queued orders in order.
pub fn apply_orders(
    mut queue: ResMut<OrderQueue>,
    mut towns: ResMut<Towns>,
    params: Res<crate::world::Params>,
    clock: Res<SimClock>,
    terrain: Res<crate::terrain::Terrain>,
) {
    let max = params.policy.max_subsidy;
    let orders = std::mem::take(&mut queue.pending);
    for order in orders {
        let Some(town) = towns.0.get_mut(order.town() as usize) else {
            continue;
        };
        let p = &mut town.policy;
        match order {
            Order::Subsidy { product, share, .. } => {
                if let Some(s) = p.subsidy.get_mut(product as usize) {
                    *s = share.clamp(0.0, max);
                }
            }
            Order::School { school, .. } => {
                p.school = school.filter(|s| (s.domain as usize) < p.charters.len());
            }
            Order::Immigration { policy, .. } => p.immigration = policy,
            Order::Charter { domain, on, .. } => {
                if let Some(c) = p.charters.get_mut(domain as usize) {
                    *c = on;
                }
            }
            Order::Secrets { domain, on, .. } => {
                let d = domain as usize;
                if d < p.charters.len() {
                    p.secrets.resize(p.charters.len(), false);
                    p.secrets[d] = on;
                }
            }
            Order::Army { share, .. } => {
                p.army_share = share.map(|s| s.clamp(0.0, params.policy.max_army_share));
            }
            Order::War { war, .. } => p.war = war,
            Order::Doctrine { doctrine, .. } => p.doctrine = doctrine,
            Order::Mint { minting, .. } => p.minting = minting,
            Order::Tax { tax, rate, .. } => match tax {
                Tax::Wealth => {
                    p.wealth_tax = rate.map(|r| r.clamp(0.0, params.policy.max_wealth_tax))
                }
                Tax::Profit => p.profit_tax = rate.map(|r| r.clamp(0.0, 1.0)),
                Tax::Income => {
                    p.income_tax = rate.unwrap_or(0.0).clamp(0.0, params.policy.max_income_tax)
                }
            },
            Order::Wages { share, .. } => {
                p.wage_share = share
                    .map(|s| s.clamp(params.policy.min_wage_share, params.policy.max_wage_share))
            }
            Order::Spending { rate, .. } => {
                p.public_spending = rate.map(|r| r.clamp(0.0, params.policy.max_public_spending))
            }
            Order::Procure {
                product, amount, ..
            } => {
                p.procurement.retain(|o| o.0 != product);
                if amount > 0.0 {
                    p.procurement.push((product, amount));
                }
            }
            Order::Loan {
                firm,
                amount,
                rate,
                days,
                ..
            } => {
                let f = firm as usize;
                if params.market.firms.on() && f < town.firms.len() {
                    let amount = amount.min(town.treasury.coins().max(0.0));
                    if amount > 0.0 {
                        town.treasury -= crate::coin::Coin::from_coins(amount);
                        town.ledger.add(crate::ledger::Flow::LoansOut, amount);
                        let firm = &mut town.firms[f];
                        firm.cash += crate::coin::Coin::from_coins(amount);
                        firm.book(crate::firms::FirmFlow::Loans, amount);
                        firm.loans.push(crate::firms::Loan {
                            left: amount,
                            rate,
                            days_left: days.max(1) as f32,
                        });
                    }
                }
            }
            Order::Imports { imports, .. } => p.food_imports = imports,
            Order::Granary { days, .. } => p.granary_days = days,
            Order::Reserve { on, .. } => p.food_reserve = on,
            Order::Walls { on, .. } => p.walls = on,
            Order::Stockpile {
                product, amount, ..
            } => {
                p.stockpile.retain(|s| s.0 != product);
                if amount > 0.0 {
                    p.stockpile.push((product, amount));
                }
            }
            Order::Raid { town: t, target } => {
                p.raid_order = (target != t).then_some(target);
            }
            Order::Siege { stance, .. } => p.siege = stance,
            Order::Sally { .. } => p.sally = true,
            Order::Hire { company, .. } => {
                use crate::war_finance::FinanceOrder;
                town.finance.orders.push(FinanceOrder::Hire(company));
            }
            Order::Dismiss { .. } => {
                use crate::war_finance::FinanceOrder;
                town.finance.orders.push(FinanceOrder::Dismiss);
            }
            Order::Bonds {
                amount, rate, days, ..
            } => {
                let ai = &params.war_finance.ai;
                town.finance
                    .orders
                    .push(crate::war_finance::FinanceOrder::Bonds {
                        amount,
                        rate: rate.unwrap_or(ai.bond_rate),
                        days: days.unwrap_or(ai.bond_term),
                    });
            }
            Order::Build { building, pos, .. } => {
                // Nothing is built in a river or off the map.
                if pos.is_some_and(|q| !terrain.buildable(q)) {
                    continue;
                }
                p.commissions.push(Commission { building, pos })
            }
        }
        queue.log.push((clock.tick, order));
    }
}
