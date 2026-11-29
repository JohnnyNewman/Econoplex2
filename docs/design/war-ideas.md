# War ideas for later

Nils approved these on 2026-11-27 as the backlog for war and battles. All
of them are now built, each with its own "Built" notes below. They came after
battle controls B and buildings as obstacles (see `battle-per-soldier.md`). Most of them only work because every
soldier is a townsperson in a real economy; that is what should make
Econoplex's wars play differently from other RTS games.

Each idea notes what it builds on and roughly how big it is.

```mermaid
flowchart LR
  OBS[Buildings as obstacles] --> WALL[Town walls and gates]
  WALL --> SIEGE[Sieges through the economy]
  CTRL[Battle controls A+B] --> ODDS[Win-chance forecast]
  CTRL --> TALK[Talks mid-battle]
  CAP[Prisoners] --> TALK
  LOOT[Loot the field] --> SIEGE
  COIN[Per-ruler coin] --> PAY[Paying for the war]
  COIN --> SIEGE
  PEOPLE[Soldiers are townsfolk] --> COST[Price of the battle]
  PEOPLE --> CAPT[Commanders as people]
```

## 1. Win-chance forecast

The squad model is fast enough to run about 20 short simulations of the rest
of a live battle in the background, from the current state and a proposed
order. The panel shows, for example, "if you charge now: 70% win, about 40
dead".

- **Builds on:** both battle models (`battle.model`, `battle.live_model`),
  and converting a soldier-model state into squad specs.
- **Watch:** the run must stay off the frame budget (a worker thread, a few
  seeds at a time), and the result must say how sure it is.
- **Size:** small to medium.
- **Built** (`battle/forecast.rs`, `systems/military/live.rs`
  `feed_forecast`):
  - **The state.** `Battle::snapshot` turns a live battle on either model
    into squad specs: each squad where it stands, with its morale, and its
    members as they are. Who is out of play (downed, taken, fled, or of a
    squad no longer on the field) has no health left, so the squad model
    leaves them out. Orders, stances and doctrines carry over, and the
    snapshot runs for the battle time left.
  - **The proposals.** The orders as given, and for each of the side's
    fighting squads: "charge now" (attack the nearest fighting enemy
    squad), "hold" and "withdraw". The enemy keeps its orders.
  - **The runs.** 20 runs per proposal on the squad model, each on its
    own seed, so a snapshot always gives the same forecast. A run counts a
    win for the side, and who of those in play dies on each side.
  - **How sure.** The chance of a win comes with a 90% range (Wilson), and
    the heading says how many runs it rests on: "Forecast (20 of 20 runs
    each on the squad model; 90% range):", then for example "if you charge
    now: 70% win (52-84%), about 40 of yours dead, 25 of theirs".
  - **Off the frame.** A `Forecaster` runs them on a thread of its own, two
    runs per proposal at a time, so the forecast firms up as it is read. It
    takes a new snapshot every 10 battle seconds once the deployment is
    over, and a newer snapshot starts over. 80 runs take 10–90 ms.
  - **In both clients.** A box at the lower left while the player's battle
    is fought.
  - **In `econoplex-sim`.** `--battle LINEUP --forecast T` fights the
    line-up T battle seconds, prints the attackers' forecast, then fights
    it out as ordered.

## 2. The price of the battle

Every soldier is a person with a trade. Clicking one shows, for example,
"Mara, baker, 3 battles". A ticker shows what the battle costs in work so far:
"lost: 2 smiths, 5 farmers, about 300 loaves a week".

- **Builds on:** members' ids, skills and jobs, and the town's production per
  worker.
- **Size:** small.
- **Built** (`battle/price.rs`, `systems/military/price.rs`):
  - **The person.** A name follows from their index in the agent store
    (`names.rs`). Their trade is the worker of their last job's skill
    (`SkillDef::worker`: baking gives "baker"); someone who never worked a
    trade is a "soldier". The battles they have fought are counted per
    person (`AgentStore::battles`, save version 18), this one included.
  - **What a fighter's week is worth.** Seven days of the value a
    worker-day at their job adds: outputs less inputs, at a typical
    worker's success rate. It is given in loaves. Everything is valued at
    the goods' base prices, not at the town's. A town's prices swing too
    far: with iron capped at five times its base and bread at a quarter of
    its base, one herder and one smelter came to 380 loaves a week. At base
    prices a smelter's week is about 10 loaves, a baker's 12, a farmer's 6.
  - **Who counts as lost.** The dead of the battle and the taken. The
    wounded who live go back to work. Who of the downed dies is only rolled
    at the end, so while a live battle goes on its ticker counts everyone
    out of the fight ("fallen: ..."), and once it is over the dead and the
    taken ("lost: ..."). A replay knows the end, so its ticker counts each
    of the lost from the moment they fell (`Replay::lost`).
  - **In both clients.** The soldier tip names the person first, in a live
    battle and in a replay: on the squad model, the first of the squad
    under the pointer who is still fighting. A ticker at the foot of the
    screen gives each side's losses.
  - **In `econoplex-sim`.** A run ends with the newest battles' costs and
    each town's losses over the run (`BattleLog::costs`).

## 3. Loot the field

Weapons and armour stay where soldiers fell. The side that holds the field
afterwards gathers them, and they go into that town's stores as real goods.
A war can arm you, or arm your enemy.

- **Builds on:** kit goods (`52_military_gear.ron`), the armory, and capture
  (PR 201 already sends prisoners' kit to the winner).
- **Watch:** this adds supply of gear, which the market and the health bands
  will feel.
- **Size:** small to medium.
- **Built** (`battle/loot.rs`, `systems/military/loot.rs`):
  - **What is left.** The weapon, armour and shield of everyone who dies of
    a field battle: the killed, and the downed who lose their roll at the
    end. The wounded who live and the taken keep theirs (the taken's goes
    to the winners already, PR 201). A dead rider's horse goes home, as
    before.
  - **Who gathers.** The side that holds the field: the raiders' town if
    the raid won, the defenders' if it was beaten back. It gathers from
    both sides' dead, its own included. With no side holding the field,
    everyone's kit goes home with them, as before.
  - **Broken.** A `military.loot_broken` share (0.3) is too broken to use
    and is thrown away. Which pieces follows from the battle's seed, so a
    live battle can say what will be gathered before it is settled.
  - **Real goods.** The rest goes into the town's armory as the same
    items, with their wear. The market counts the armory as its stock of
    kit, so gathered gear lowers its price and can arm the town's own
    soldiers at the next muster, or be sold.
  - **In both clients.** Once a battle is over, the price ticker adds a
    line: "Ashford gathered: 12 iron spears, 4 mail shirts". It shows for a
    live battle once the fighting is over, and at the end of a replay.
  - **In `econoplex-sim`.** The Battles section gives each battle's
    gathering and each town's over the run.

## 4. Talks in the middle of a battle

Pause and offer terms: tribute, a prisoner swap, or giving up a town. The
other side decides from its morale, its losses and how its economy is doing.
Battles can end without a massacre.

- **Builds on:** the live-battle pause, prisoners, per-ruler coin, and the
  planner's view of a town's strength.
- **Size:** medium to large, because it needs a simple diplomacy model.
- **Built** (`parley.rs`; parameters in `parley` in models.ron; carried
  out in `systems/military/parley.rs`):
  - **The terms.** Tribute (one side pays the other coin in its own
    currency, at once or in daily instalments over `tribute_days`), a
    prisoner swap, a ceasefire, or the defenders giving up their town.
    Every accepted term ends the battle where it stands (`Battle::stop`):
    nobody holds the field, each side carries off its own fallen, the
    wounded live, and the raiders go home without plunder. Each side keeps
    the prisoners it took unless the terms swap them.
  - **Carried out through what exists.** Tribute goes through
    `market::pay_abroad` and is booked as tribute paid and received;
    instalments are owed in `Town::talks` and paid each step (save
    version 21). Prisoners go to their captors as in a battle won. A town
    given up is conquered (`fight::conquer`, which costs its trust as a
    conquest does); a tributary that raided its ruler is set free.
  - **The decision.** The side offered terms adds up how much it wants the
    fighting over and what the terms are worth to it, and accepts at 0 or
    more:
    - `w_odds` (1.0) × (½ − its chance of winning if it fights on);
    - `w_losses` (0.6) × its share of fighters out of the fight;
    - `w_morale` (0.4) × (1 − the morale of its squads still fighting);
    - `w_hardship` (0.3) × how badly its town is doing: what its coin has
      lost, what its citizens' trust has lost, and how far its food is
      below `food_months` (3);
    - less `pride` (0.3);
    - plus the terms' value in stakes. The stake is `stake_days` (30) of
      a soldier's pay for everyone on the field. Tribute is counted in
      the common unit, so a weak coin buys less peace, and tribute over
      time is worth `later` (0.8). A swap is worth `prisoner_value` (0.6)
      for all of one's men back, and a town `yield_value` (0.8).
  - **The odds.** In the player's battle, the forecast's (20 runs from
    where the battle stands); in auto-resolved battles, a quick estimate
    from who still stands, their health, skill and squads' morale. Talks
    need both sides still to have a squad fighting.
  - **The AI.** Every `ai.check_seconds` (10) of battle time from 20 s
    on, a side whose quick odds are under `ai.losing_below` (0.15) with
    `ai.min_lost` (40%) of its fighters out offers the cheapest terms both
    sides would accept: a ceasefire, a swap, tribute of each of `offers`
    (0.25 to 1 stakes), then its own town. In an auto-resolved battle the
    other side answers at once; in the player's battle the offer waits
    for the player, and the battle holds.
  - **In both clients.** A "Parley" button holds the battle and opens a
    panel: the player's odds by the forecast, each term the player can
    offer with the other side's likely answer, and what the other side
    offers, to accept or refuse. A battle ended by terms says so.
  - **In `econoplex-sim`.** `--battle LINEUP --parley T:TERMS` fights the
    line-up T seconds, has the attackers offer TERMS (`ceasefire`, `swap`,
    `yield`, `pay N [DAYS]`, `demand N [DAYS]`) and prints the answer
    with its reasons; `--parley auto` fights it with the AI's talks. The
    Battles section says which battles ended by terms, and the batch
    table has a "terms" column.
  - **Measured.** Over 16 seeds and 30 years (main first, then with
    this): 13.9 of 68.0 raids a run end by terms, so 72% of raids are won
    outright against 85%. Fewer die (283 against 331 fallen) and fewer
    are carried off (264 captives against 296). Conquests are about the
    same (11.9 against 10.1, within the spread between seeds), some of
    them now towns given up. The population ends at 2440 against 2339.
    The health bands hold: the end-of-winter reserve is 5.4 months
    against 5.6 (± 0.8 and 0.9 between seeds), and happiness is 0.35 on
    both.

## 5. Sieges through the economy

Cut a town's caravans and its granary decides how long it holds out. You build
siege works from building materials, and the town's coin loses value as it
starves.

- **Builds on:** town walls (below), caravans, granaries, building materials
  and per-ruler exchange rates.
- **Size:** large.
- **Built** (`siege.rs`; parameters in `siege` in models.ron; carried out
  in `systems/military/siege.rs`, with a raid's `siege` field, save version
  22):
  - **Laying a siege.** A raid that reaches a town with
    `min_wall` (75%) of its ring standing may sit down outside instead of
    storming. It stops there; the siege runs each step until the town gives
    up, the besiegers storm, or they go home. Only one town besieges a town
    at a time: other raids turn back, and the planner does not pick it.
  - **Caravans are cut.** No caravan runs to or from a besieged town, it
    buys no food abroad, and its workers stay inside the walls (nature
    sites outside the ring are left).
  - **Hunger.** The town eats what it holds through the food and nutrition
    systems as before. Its hunger is the share of residents starving,
    smoothed over `hunger_days` (3). At `surrender_at` (0.3) it gives up
    and is conquered.
  - **Coin and trust.** A besieged town's coin aims `coin_hunger` (0.5)
    lower at full hunger, on top of trust, and its citizens lose
    `trust_hunger` (0.02) of trust a day at full hunger.
  - **Siege works.** The camp builds, in turn, a camp (20 wood, 10 thatch,
    2 days), a ram (6 beams, 10 wood, 4 days) and ladders (15 wood, 2
    days), taking the materials from its home town's market. The camp
    saves `camp_saves` (half) of the camp pay. The ram batters
    `ram_batter` (5) hit points a day off the weakest standing piece of
    wall. Ladders take `ladders_cut` (half) off the wall's cover and
    higher ground when the camp storms.
  - **Upkeep.** Each besieger costs `camp_pay` (half) a soldier's pay a
    day on top, from the home treasury. A supply train keeps
    `supply_days` (15) of food in the packs from home. When home cannot
    feed the camp, the besiegers go home.
  - **Relief and sallies.** An ally of the town with `relief_ratio` (1)
    times the besiegers at home marches to relieve it. A relieving army
    and a garrison that sallies (when ordered, when it has `sally_ratio`
    (1.2) times the besiegers, or once `sally_hunger` (0.15) hungry) fight
    the camp in the open field. These battles are auto-resolved, without
    talks.
  - **The AI.** Each town's raids have a siege stance: auto, starve, storm
    or leave. On auto, a raid at a walled town storms an open breach. It
    besieges when the town's food lasts at most `starve_within` (120) days
    and its home can feed the camp as long. It goes home when it is weaker
    than `leave_below` (0.8) of the town, and otherwise storms. Once the
    siege is laid, it storms a breach unless the town will starve within
    `starve_soon` (70) days. After `max_days` (200), it storms if it is
    stronger and goes home if not.
  - **Player controls.** Orders `siege <town> auto|starve|storm|leave`
    and `sally <town>`. Both clients' governance panels have a "siege"
    row with the stance, a sally button, and what the town's raids are
    doing (laying siege, the works, the town's hunger) or who besieges
    it. The 3D client's `--order DAY:TEXT` gives orders during the
    `--days` run ahead.
  - **In `econoplex-sim`.** The event log has "laid siege" and "gave up
    to a siege". The batch table has "sieges" and "surr" columns (sieges
    laid and towns that gave up, per run).
  - **Measured.** Over 16 seeds and 30 years (main first, then with
    this, raids auto-resolved on the soldier model), 1.6 sieges are laid
    per run (± 2.2 between seeds) and 0.44 towns give up to one, so 27%
    of sieges end in surrender. The rest end in a storm, a sally or
    relief, or the besiegers going home after `max_days` or when home
    cannot feed them. Raids (67.9 and 65.6 a run), raids won (66% and
    67%), conquests (9.8 and 10.1) and the fallen (280 and 264) stay
    within the spread between seeds. The population ends at 2466 and
    2479. The health bands hold: starve% is 0.00 and 0.03 (± 0.03), the
    end-of-winter reserve is 5.30 and 5.40 months, and happiness is 0.36
    and 0.35.
  - **Tuned for hunger.** At first no town gave up in the batch. The ram
    (then 25 hit points a day) breached at day 45 to 60 while the town
    still had 40 to 100 days of food, and the AI stormed the breach
    unless the food would run out within 20 days. Now the ram batters 5
    a day, so a town repairing its wall can keep up with it, the AI
    waits at a breach while the town's food runs out within 70 days, and
    a siege lasts at most 200 days. Towns stocked for longer are still
    stormed. A town gives up some 75 to 190 days into a siege.

## 6. Commanders as people

A captain raises the morale of the squads around them. If they fall, the line
wavers. A ruler can lead in person, which is a big bonus and a big risk.

- **Builds on:** soldier-model morale (it is per soldier, so a morale aura
  is natural), and rulers.
- **Size:** medium.
- **Built** (`battle/captains.rs`, `systems/military/captains.rs`):
  - **Who.** Each side gets a captain per `per` fighters (25), rounded up,
    at most one per squad: its best fighters still able to fight. In a
    raid, best means most battles fought, then most skill
    (`store.battles`). In a line-up it means battles survived, then skill.
    A battle's snapshot keeps its captains, so the forecast fights with
    them.
  - **Aura.** Each second, everyone of a captain's side within `radius`
    (25 m) gets `aura` (0.008) morale back, up to the morale they came
    with, even while fighting. On the soldier model this is per soldier.
    On the squad model it applies to squads whose centre is within reach
    of the captain's squad. It is a rate, scaled by each model's step.
  - **Fall.** When a captain goes down or is taken, everyone of their
    side within `shock_radius` (30 m) loses `shock` (0.15) morale at once,
    the steadier less. The line wavers.
  - **A ruler in person.** A town's doctrine can have its ruler lead its
    force (governance: "ruler: stays home / leads in person"; the order
    `doctrine <town> <posture> <prisoners> lead`). No ruler is modelled as
    a person yet, so the side's best fighter leads as its ruler. Their
    aura is twice a captain's and reaches 1.5 times as far. If they fall,
    their whole side loses `ruler_shock` (0.3) morale. If they are killed
    or taken, their town pays: its people lose `ruler_unrest` (0.15)
    happiness, the towns it ruled go free in the turmoil (each counting a
    revolt), and it counts `war.rulers_lost`.
  - **What it does.** In a line-up of 25 swordsmen against 35 (12 seeds),
    one near-unkillable captain keeps the 25 in the fight longer: about
    4% on the squad model and about 23% on the soldier model. A ruler
    keeps them longer still (about 26% and 30%). A captain who falls to
    the first blow breaks them sooner than no captain at all, and a ruler
    who falls sooner still.
  - **Shown.** Both clients draw a banner over each commander still in
    the fight, in their side's colour, and a ruler's in gold. The pointer
    on one names them by rank: "Captain Mara, baker, 5 battles". The
    matchup tests and the weather tests fight without captains, so as to
    measure only what they test.

## 7. Weather and terrain that bite

Rain spoils bowstrings, mud slows horses, and night shortens how far soldiers
can see.

- **Builds on:** the existing weather, ground and night systems; battles
  would just read them.
- **Size:** small to medium.
- **Built** (`battle/weather.rs`):
  - **The conditions.** A raid's battle is fought in the weather at the
    town fought over, when the raid arrives (`Conditions::at`), each from
    0 to 1:
    - rain: the rain falling there (not snow);
    - mud: the wet ground, unless snow covers it;
    - snow: the snow cover;
    - dark: 1 at night, 0.3 at dawn and dusk.
  - **The effects.** The strengths are content (`battle.weather` in
    models.ron). Each is a share at the worst of its condition:
    - rain: bows shoot 40% slower and arrows lose 0.25 attack bonus, both
      growing with the square of the rain (a drizzle hardly matters).
      `heavy_rain` can also put every shot at disadvantage (two d20, the
      lower) from some rain on, but it is off (above 1): stacked on the
      rest, it left bows useless;
    - mud: men lose 25% of their speed, horses 55%, and a charge 70% of
      its extra damage;
    - snow: everyone loses 15% of their speed;
    - night: bows lose 15% of their range, and shots past 100 m are at
      disadvantage once it is at least half dark.
  - **On both models.** The models read the effective numbers through
    `BattleParams` (`paces`, `charge`, `shot_rate`, `shot_range`,
    `shot_bonus`, `shot_disadvantage`). They are rates and speeds, which
    the models integrate over their step, so a battle in mud comes out the
    same at any step (tested). A forecast's snapshot carries the conditions
    with the battle's parameters.
  - **What it does.** Archers are hampered, not useless. Against
    swordsmen they bring down about 80% of their dry losses in half rain,
    40-50% in full rain, and about 45% at night, on both models (100
    seeds). Mud holds horse archers back from spearmen (fewer brought
    down, more time), and lets archers shoot longer at men wading towards
    them. Snow draws a battle out.
  - **Shown.** Both clients' battle panels say the conditions under the
    status, for example "Rain: bows slowed, mud: horses slowed,
    charges blunted", and the forecast box counts with them ("In the
    weather: ..."). `econoplex-sim` names them for each battle in its
    Battles section, and `--battle` takes them from
    `--set battle.conditions.mud=1` and the like.

## 8. Paying for the war

Hire mercenaries with coin, or borrow from your own citizens through war
bonds. Lose the war, and your currency and your citizens' trust both drop.

- **Builds on:** per-ruler currencies and exchange rates.
- **Size:** medium.
- **Built** (`war_finance.rs`; parameters in `war_finance` in models.ron):
  - **Mercenaries.** A pool of four companies is for hire (the Grey
    Company's pikes, the Free Lances, the Red Bolts' crossbows, the Iron
    Axes), each by one town at a time.
    - **Price.** A man's day costs `pay` (1.5) in the common unit, times
      1 + `demand` × the share of the pool already hired, in the hiring
      town's coin at its value. A coin worth half pays twice as much of
      itself. A company takes `bounty_days` (10) of pay up front.
    - **Fighting.** A company marches with its town's raids, and defends
      the town while it is at home, as a squad of its own on the field with
      its own kit. The raid planner's forecast counts the companies on both
      sides.
    - **Losses.** Its dead and captured are not townsfolk. They leave the
      company (a company under `min_men` breaks up), are counted apart
      (`Finance::fallen`, not `war.fallen`), and the price-of-battle ticker
      names them "mercenary", with no week's work lost. A mercenary is a
      captain only where no townsperson can be, and never the ruler.
    - **Pay.** A company is paid each step from the treasury. It takes no
      coin worth less than `accept_coin` (0.5), and leaves once it is owed
      `desert_days` (15) of pay (a town that only holds coin can also run
      dry).
    - **Where the coin goes.** The companies hold what they are paid as
      the town's coin abroad (`Finance::purse`), which weighs on its
      exchange rate like any coin held abroad. Each day they spend `spend`
      (2%) of it on the town's goods (not food, buildings, tools or
      weapons), which leave with them. Money is conserved.
  - **War bonds.** A ruler borrows its own coin from its residents at a
    yearly rate over a term, repaid in instalments with interest (the
    firms' `Loan`).
    - **Who lends.** Each adult lends `bond_uptake` (0.2) × trust × (1 +
      `bond_rate_pull` × rate) of their savings above `savings_floor` (20),
      at most half of it.
    - **Repayment.** A dead lender's share stays in the treasury. An
      instalment the treasury cannot pay is a default and costs
      `trust_default` (0.15) of trust.
  - **Trust.** Each town's citizens' trust in their rulers, 1 at the start.
    - **What costs it.** A defence lost costs 0.1, being conquered another
      0.25, and the ruler killed or taken leading in person 0.2.
    - **The coin.** A loss knocks the coin's value down at once by
      `coin_shock` (0.2) per trust lost, with towns issuing their own coin.
      The exchange rate then aims at trust^`trust_weight` of where it
      would.
    - **Recovery.** Trust comes back at `trust_recovery` (0.2%) of the gap
      a day.
    - **What it changes.** While it is short of 1, its people lose
      `trust_mood` × (1 − trust) happiness a day, and they lend less.
  - **AI governors.**
    - **Hiring.** Hire the next free company while the largest army next
      door is more than 1.5 times their soldiers and mercenaries (at most
      two, with their coin worth 0.7 or more and trust 0.4 or more). Let
      the last go once the rest are 1.2 times that army, the coin is too
      weak, or the town is conquered.
    - **Borrowing.** While money is short (prices rising, or a treasury
      low), issue 120 days of the companies' pay in war bonds at 8% over
      two years.
  - **Player controls.** Orders `hire <town> [<company>]`, `dismiss
    <town>` and `bonds <town> <amount> [<rate> <days>]`. Both clients'
    governance panels have a "mercenaries" row (hire, dismiss, the
    companies hired and the next one's day's pay) and a "war bonds" row
    (issue `bond_per_head` per resident, bonds owed, trust).
  - **Measured.** The batch table has columns money (each town's coin in
    circulation per resident), coin lo and coin hi (the weakest and
    strongest coin at the end), trust, bonds (owed per resident) and hires
    (companies hired over the run). Over 16 seeds and 30 years (main
    first, then with this): money 259 and 228 per resident (± 134 and 118
    between seeds), coin lo 0.65 and 0.38, coin hi 1.16 and 1.12. With it,
    trust ends at 0.77 on average, bonds owed at 0.16 per resident, and 2.9
    companies are hired per run. Happiness is 0.36 on both, and the health
    bands hold: the end-of-winter reserve is 5.5 months, against 5.9.
    Towns that lose wars now end with weaker coin. The weakest coin is
    worth about 0.4 of the common unit, against 0.65 on main.

## 9. Ride along with a soldier

In 3D, follow one soldier at eye level through the fight. It's mostly for show
(and a trailer), but cheap.

- **Builds on:** per-soldier live positions and the 3D camera.
- **Size:** small.
- **Built** (`battle/ride.rs`, shared; game3d and game `ride.rs`):
  - **Who.** `J`, or the button on the card while a squad of yours is
    selected, rides with the soldier of yours under the
    pointer, else the one nearest the middle of the first selected squad
    (`Ride::start`).
  - **Following.** Each frame `Ride::follow` checks they are still in the
    fight (on their feet or running, not down or fled). When they fall the
    ride goes on with the comrade nearest them, of their squad if one is
    left, else of their side; with nobody left, or once the battle has
    left the field, the ride is over. `Ride::eye` gives where their eyes are and the way
    they look: the soldier themself on the soldier model, the middle of
    their squad looking along its front on the squad model.
  - **3D.** The camera eases down from the strategy view to their
    figure's eyes (higher on a horse), a little ahead of its head and
    looking their way, and eases on to the next comrade when one falls. While
    riding, the near plane comes in and the tilt-shift blur is off. `J`
    again or "Back to the field" gives back the strategy camera, looking
    at where the ride ended.
  - **2D.** The camera closes in on the rider, keeps them in the middle,
    and rings them with a line the way they face.
  - **The card** (`Ride::card`), above the price ticker in 3D and at
    the lower right in 2D: "Riding with Mara, baker, 3 battles", their squad and hit
    points (and "running" when they run), and who fell before them.
  - `--rts-demo ride` starts a ride by itself, for screenshots.

## 10. Town walls and gates

**Built** (see "Town walls" in `battle-per-soldier.md`). A town builds a
ring of wall pieces sized to its layout, a gate where each road crosses it:
a timber palisade first, a stone wall once it can build one, a piece at a
time from materials and labour like any building. Pieces weather and are
mended. The governor orders walls once a town has been raided and can pay
for them; the player orders them from governance in either client. In battle
each piece is a wall obstacle and each gate opens only for the defenders.
Attackers batter a piece (blunt weapons best) until it is a breach, and
defenders man the wall and then plug the breach. The damage stays until the
town mends it.

- **Builds on:** buildings as obstacles, building materials, and the
  existing wall rules in the battle model.
- **Size:** medium. It is the first step toward sieges (5).

## Dropped

- **Orders carried by messenger.** Orders would reach squads after a delay
  that grows with distance from the commander. Nils dropped it on
  2026-11-27, because it would frustrate many players.

## Suggested order

1. Town walls (10), right after buildings as obstacles (done).
2. Price of the battle (2), loot (3) and the win-chance forecast (1): small,
   and unlike other games.
3. Weather and terrain (7) and ride-along (9).
4. Commanders (6) and paying for the war (8).
5. Talks (4), then sieges (5).
