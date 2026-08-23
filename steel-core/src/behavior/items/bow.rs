//! Vanilla `BowItem`: drawing, releasing and firing arrows.

use std::sync::Arc;

use glam::DVec3;
use steel_macros::item_behavior;
use steel_registry::data_components::vanilla_components::ItemUseAnimation;
use steel_registry::item_stack::ItemStack;
use steel_registry::stat::vanilla_stat_types;
use steel_registry::vanilla_item_tags::ItemTag;
use steel_registry::{sound_events, vanilla_entities, vanilla_items};

use crate::behavior::ItemBehavior;
use crate::behavior::{InteractionResult, UseItemContext};
use crate::enchantment_helper;
use crate::entity::entities::ArrowEntity;
use crate::entity::{Entity, LivingEntity, Projectile, SharedEntity, next_entity_id};
use crate::inventory::container::Container as _;
use crate::player::Player;
use crate::world::World;

/// Vanilla `BowItem.getUseDuration`: effectively "until released".
const MAX_DRAW_DURATION: i32 = 72000;
/// Vanilla multiplies the draw power by this to get the arrow's launch speed.
const ARROW_LAUNCH_SPEED: f32 = 3.0;
/// Vanilla ignores releases below this draw power.
const MIN_LAUNCH_POWER: f32 = 0.1;
/// Vanilla spread applied to a bow shot.
const SHOT_UNCERTAINTY: f32 = 1.0;
/// Durability the bow loses per shot.
const DURABILITY_PER_SHOT: i32 = 1;

/// Where the ammo for a shot came from.
#[derive(Debug, Clone, Copy)]
enum AmmoSlot {
    /// The off-hand stack.
    OffHand,
    /// The selected hotbar stack.
    Selected,
    /// A main inventory slot.
    Inventory(usize),
}

/// Bow behavior.
#[item_behavior]
pub struct BowItem;

impl ItemBehavior for BowItem {
    /// Vanilla `BowItem.use`: drawing only starts when there is something to fire.
    fn use_item(&self, context: &mut UseItemContext) -> InteractionResult {
        let has_ammo = find_ammo(context.player).is_some();
        if !has_ammo && !context.player.has_infinite_materials() {
            return InteractionResult::Fail;
        }

        context.player.start_using_item(context.hand);
        InteractionResult::Consume
    }

    fn get_use_duration(&self, _stack: &ItemStack, _user: &dyn LivingEntity) -> i32 {
        MAX_DRAW_DURATION
    }

    fn get_use_animation(&self, _stack: &ItemStack) -> ItemUseAnimation {
        ItemUseAnimation::Bow
    }

    /// Vanilla `BowItem.releaseUsing`.
    fn release_using(
        &self,
        stack: &mut ItemStack,
        world: &Arc<World>,
        user: &dyn LivingEntity,
        time_left: i32,
    ) -> bool {
        let Some(player) = user.as_player() else {
            return false;
        };

        let ammo = find_ammo(player);
        let has_infinite_materials = player.has_infinite_materials();
        if ammo.is_none() && !has_infinite_materials {
            return false;
        }

        let power = power_for_draw_time(MAX_DRAW_DURATION - time_left);
        if power < MIN_LAUNCH_POWER {
            return false;
        }

        let arrow_stack = ammo.map_or_else(
            || ItemStack::new(&vanilla_items::ARROW),
            |slot| take_one_arrow(player, slot, has_infinite_materials),
        );

        fire_arrow(world, player, stack, &arrow_stack, power);

        // Vanilla's shot pitch drifts up the longer the bow was drawn.
        let pitch = 1.0 / (rand::random::<f32>() * 0.4 + 1.2) + power * 0.5;
        world.play_sound_at(
            &sound_events::ENTITY_ARROW_SHOOT,
            player.sound_source(),
            player.position(),
            1.0,
            pitch,
            None,
        );

        stack.hurt_and_break(DURABILITY_PER_SHOT, has_infinite_materials);
        player.award_stat(&vanilla_stat_types::ITEM_USED, stack.item());
        true
    }
}

/// Vanilla `BowItem.getPowerForTime`.
fn power_for_draw_time(draw_ticks: i32) -> f32 {
    let power = draw_ticks as f32 / 20.0;
    let power = power.mul_add(power, power * 2.0) / 3.0;
    power.min(1.0)
}

/// Finds the stack a bow would fire, mirroring vanilla `Player.getProjectile`:
/// the held projectiles first, then the rest of the inventory.
fn find_ammo(player: &Player) -> Option<AmmoSlot> {
    let inventory = player.inventory.lock();

    if inventory
        .get_offhand_item()
        .item()
        .has_tag(&ItemTag::ARROWS)
    {
        return Some(AmmoSlot::OffHand);
    }
    if inventory.with_selected_item(|item| item.item().has_tag(&ItemTag::ARROWS)) {
        return Some(AmmoSlot::Selected);
    }

    inventory
        .get_items()
        .iter()
        .position(|item| item.item().has_tag(&ItemTag::ARROWS))
        .map(AmmoSlot::Inventory)
}

/// Consumes one arrow from `slot` and returns what was fired.
fn take_one_arrow(player: &Player, slot: AmmoSlot, has_infinite_materials: bool) -> ItemStack {
    let mut inventory = player.inventory.lock();
    let stack = match slot {
        AmmoSlot::OffHand => inventory.get_offhand_item_mut(),
        AmmoSlot::Selected => inventory.get_selected_item_mut(),
        AmmoSlot::Inventory(index) => inventory.get_item_mut(index),
    };

    let fired = stack.copy_with_count(1);
    if !has_infinite_materials {
        stack.shrink(1);
    }
    fired
}

/// Spawns the arrow the bow just launched.
fn fire_arrow(
    world: &Arc<World>,
    player: &Player,
    bow: &ItemStack,
    arrow_stack: &ItemStack,
    power: f32,
) {
    let position = player.position();
    // Vanilla spawns arrows slightly below eye level.
    let spawn_position = DVec3::new(position.x, player.get_eye_y() - 0.1, position.z);

    let arrow = Arc::new(ArrowEntity::new(
        &vanilla_entities::ARROW,
        next_entity_id(),
        spawn_position,
        Arc::downgrade(world),
    ));
    arrow.set_pickup_item(arrow_stack.copy_with_count(1));
    arrow.set_fired_from_weapon(Some(bow.copy_with_count(bow.count())));

    if let Some(owner) = world.players.get_by_uuid(&player.gameprofile.id) {
        let owner: SharedEntity = owner;
        arrow.set_arrow_owner(Some(&owner));
    } else {
        arrow.set_owner_uuid(Some(player.gameprofile.id));
    }

    // A fully drawn bow fires critical arrows.
    if (power - 1.0).abs() < f32::EPSILON {
        arrow.set_crit_arrow(true);
    }

    let (yaw, pitch) = player.rotation();
    arrow.shoot_from_rotation(
        player,
        pitch,
        yaw,
        0.0,
        power * ARROW_LAUNCH_SPEED,
        SHOT_UNCERTAINTY,
    );

    let entity: SharedEntity = arrow;
    if let Err(error) = world.try_add_entity(entity.clone()) {
        log::debug!("failed to spawn arrow: {error}");
        return;
    }

    // Flame and friends act on the projectile once it exists in the world.
    let mut weapon = bow.copy_with_count(bow.count());
    enchantment_helper::on_projectile_spawned(world, &mut weapon, entity.as_ref(), Some(player));
}
