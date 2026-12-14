//! Tests for team alliances (team colours, friendly fire prevention, allied cooperation,
//! and team conquest victory).

use kings_cove_engine::{
    Action, Building, BuildingKind, Enchantment, Game, MageBranch, MageSpellTarget, Phase, PlayerId,
    RepairTarget, Rng, Road, RuleError, Spell, Target, Team, TileBuilding, TileBuildingKind, TileId, Unit, UnitId,
    UnitKind,
    balance::{self, Settings},
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);
const P2: PlayerId = PlayerId(2);
const P3: PlayerId = PlayerId(3);

fn four_player_team_game(teams: [Team; 4]) -> (Game, Rng) {
    let mut rng = Rng::new(88);
    let names = vec!["Alice".into(), "Bob".into(), "Carol".into(), "Dave".into()];
    let mut g = Game::new_with_teams(&names, &teams, &Settings::default(), &mut rng);
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.robbers.clear();
    g.items.clear();
    g.structures.clear();
    (g, rng)
}

#[test]
fn allies_block_friendly_fire_allow_stacking_wards_repair_and_mend() {
    let (mut g, mut rng) = four_player_team_game([Team::Red, Team::Red, Team::Blue, Team::Blue]);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();
    let v_shared = g.board.tile(t0).vertices[0];
    let e_shared = g.board.tile(t0).edges[0];

    // Give P1 (Red ally) a damaged Town, damaged Road, damaged Armory, damaged Knight, and a Ward over t1.
    let mut ally_town = Building::new(P1, BuildingKind::Town);
    ally_town.hp = 2;
    g.buildings[v_shared.index()] = Some(ally_town);
    g.roads[e_shared.index()] = Some(Road { owner: P1, hp: 1 });
    let mut ally_armory = TileBuilding::new(P1, TileBuildingKind::Armory);
    ally_armory.hp = 2;
    g.tile_buildings[t1.index()] = Some(ally_armory);
    let mut ally_knight = Unit::new(UnitId(10), P1, UnitKind::Knight, t1);
    ally_knight.hp = 2;
    g.units.push(ally_knight);
    g.enchantments.push(Enchantment { tile: t1, spell: Spell::Ward, caster: P1, last_round: 10 });

    // Give P0 (Red) a Knight, Villager, and Lv 3 Battlemage + Lv 2 Warden Mage.
    let mut k0 = Unit::new(UnitId(1), P0, UnitKind::Knight, t0);
    k0.ap = 2;
    k0.action_ready = true;
    let mut v0 = Unit::new(UnitId(2), P0, UnitKind::Villager, t0);
    v0.ap = 2;
    v0.action_ready = true;
    let mut bm = Unit::new(UnitId(3), P0, UnitKind::Mage, t0);
    bm.level = 3;
    bm.mage_branch = Some(MageBranch::Battlemage);
    bm.ap = 2;
    bm.action_ready = true;
    let mut wm = Unit::new(UnitId(4), P0, UnitKind::Mage, t2);
    wm.level = 2;
    wm.mage_branch = Some(MageBranch::Warden);
    wm.ap = 2;
    wm.action_ready = true;
    g.units.extend([k0, v0, bm, wm]);
    g.players[0].resources.mana = 20;

    // 1. Friendly fire is completely blocked (unit, building, road, tile building, Bolt, Shatter).
    assert_eq!(g.can_attack(P0, UnitId(1), Target::Unit(UnitId(10))), Err(RuleError::InvalidTarget));
    assert_eq!(g.can_attack(P0, UnitId(1), Target::Building(v_shared)), Err(RuleError::InvalidTarget));
    assert_eq!(g.can_attack(P0, UnitId(1), Target::Road(e_shared)), Err(RuleError::InvalidTarget));
    assert_eq!(g.can_attack(P0, UnitId(1), Target::TileBuilding(t1)), Err(RuleError::InvalidTarget));
    assert_eq!(
        g.can_cast_mage_spell(P0, UnitId(3), Spell::Bolt, MageSpellTarget::Tile(t1)),
        Err(RuleError::SpellTarget)
    );
    assert_eq!(
        g.can_cast_mage_spell(P0, UnitId(3), Spell::Shatter, MageSpellTarget::Building(v_shared)),
        Err(RuleError::SpellTarget)
    );

    // 2. Allied Ward does NOT block or harm teammate, and allied units can stack on the same tile!
    assert!(!g.warded_against(t1, P0));
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().tile, t1);
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, balance::KNIGHT_HP, "ally ward dealt 0 damage");

    // 3. Villager can Repair teammate's damaged Town.
    g.apply(P0, Action::Repair { unit: UnitId(2), target: RepairTarget::Building(v_shared) }, &mut rng).unwrap();
    assert_eq!(g.building(v_shared).unwrap().hp, 2 + balance::REPAIR_AMOUNT);

    // 4. Warden Mage can Mend teammate's wounded Knight.
    g.apply(P0, Action::CastMageSpell { unit: UnitId(4), spell: Spell::Mend, target: MageSpellTarget::Tile(t1) }, &mut rng)
        .unwrap();
    assert_eq!(g.unit(UnitId(10)).unwrap().hp, 2 + balance::MEND_HEAL);
}

#[test]
fn team_victory_requires_eliminating_all_opposing_teams() {
    let (mut g, mut rng) = four_player_team_game([Team::Red, Team::Red, Team::Blue, Team::Blue]);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();
    let v_p0 = g.board.tile(t0).vertices[0];
    let v_p2 = g.board.tile(t1).vertices[0];
    let v_p3 = g.board.tile(t2).vertices[0];

    // Suppose P1 (Red) was already eliminated earlier; P0 (Red) faces P2 & P3 (Blue).
    g.players[1].eliminated = true;
    g.buildings[v_p0.index()] = Some(Building::new(P0, BuildingKind::Town));
    let mut b2 = Building::new(P2, BuildingKind::Outpost);
    b2.hp = 1;
    g.buildings[v_p2.index()] = Some(b2);
    let mut b3 = Building::new(P3, BuildingKind::Outpost);
    b3.hp = 1;
    g.buildings[v_p3.index()] = Some(b3);

    let mut ram1 = Unit::new(UnitId(1), P0, UnitKind::BatteringRam, t1);
    ram1.action_ready = true;
    let mut ram2 = Unit::new(UnitId(2), P0, UnitKind::BatteringRam, t2);
    ram2.action_ready = true;
    g.units.extend([ram1, ram2]);

    // Destroying P2's final building eliminates P2, but Blue still has P3 -> game continues!
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Building(v_p2) }, &mut rng).unwrap();
    assert!(g.is_eliminated(P2));
    assert!(g.winner().is_none(), "Blue team still has P3 alive");

    // Destroying P3's final building eliminates the last Blue player -> Red team wins!
    g.apply(P0, Action::Attack { unit: UnitId(2), target: Target::Building(v_p3) }, &mut rng).unwrap();
    assert!(g.is_eliminated(P3));
    assert_eq!(g.winning_team(), Some(Team::Red));
    assert!(g.is_winner(P0));
    assert!(g.is_winner(P1), "eliminated Red teammate shares team victory");
    assert!(!g.is_winner(P2));
    assert!(!g.is_winner(P3));
}
