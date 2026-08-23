//! Vanilla `AbstractArrow` / `Arrow`: the flying, sticking, pick-up-able arrow.

use std::sync::{Arc, Weak};

use glam::DVec3;
use simdnbt::borrow::NbtCompound as BorrowedNbtCompoundView;
use simdnbt::owned::NbtCompound;
use steel_macros::entity_behavior;
use steel_protocol::packets::game::{CGameEvent, GameEventType, SoundSource};
use steel_registry::blocks::block_state_ext::BlockStateExt as _;
use steel_registry::entity_type::EntityTypeRef;
use steel_registry::item_stack::ItemStack;
use steel_registry::vanilla_entity_data::ArrowEntityData;
use steel_registry::{sound_events, vanilla_damage_types, vanilla_entities, vanilla_items};
use steel_utils::BlockPos;
use steel_utils::locks::SyncMutex;
use steel_utils::{DowncastType, DowncastTypeKey};

use crate::enchantment_helper::{self, EnchantmentDamageContext, EnchantmentPostAttackContext};
use crate::entity::damage::DamageSource;
use crate::entity::{
    Entity, EntityBase, EntityBaseLoad, EntitySyncedData, LivingEntity, Projectile, ProjectileBase,
    ProjectileHit, RemovalReason, SharedEntity,
};
use crate::inventory::container::Container as _;
use crate::player::Player;
use crate::world::{ClipHitResult, World};

/// Vanilla `AbstractArrow.getDefaultGravity`.
const DEFAULT_GRAVITY: f64 = 0.05;
/// Vanilla `AbstractArrow.getAirDrag`.
const AIR_DRAG: f64 = 0.99;
/// Vanilla `AbstractArrow.getWaterInertia`.
const WATER_INERTIA: f64 = 0.6;
/// Ticks an arrow lies in the ground before vanilla despawns it.
const DESPAWN_TICKS: i32 = 1200;
/// Ticks the arrow visually shakes after sticking into a block.
const SHAKE_TICKS: i32 = 7;
/// Vanilla default `AbstractArrow.baseDamage`.
const BASE_DAMAGE: f64 = 2.0;
/// Bit in the synced flags marking a critical arrow.
const CRIT_FLAG: i8 = 1;
/// Seconds a burning arrow sets its target alight for.
const FIRE_ARROW_IGNITE_SECONDS: i32 = 5;
/// Vanilla slows a bounced-off arrow to this fraction of its speed.
const DEFLECTED_VELOCITY_SCALE: f64 = 0.2;
/// Below this squared speed vanilla treats a bounced arrow as come to rest.
const STALLED_VELOCITY_SQ: f64 = 1.0e-7;
/// Vanilla shift applied to the arrow's resting place after a block hit.
const BLOCK_HIT_BACKOFF: f64 = 0.05;

/// How an arrow may be picked back up, vanilla `AbstractArrow.Pickup`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowPickup {
    /// Nobody can pick this arrow up.
    Disallowed,
    /// Anyone can pick it up into their inventory.
    Allowed,
    /// Only players with infinite materials may pick it up, and it is not added
    /// to their inventory.
    CreativeOnly,
}

/// Runtime state of an arrow that vanilla keeps outside of synced data.
#[derive(Debug)]
struct ArrowState {
    base_damage: f64,
    shake_time: i32,
    life: i32,
    in_ground_time: i32,
    pickup: ArrowPickup,
    pickup_item: ItemStack,
    fired_from_weapon: Option<ItemStack>,
    pierced_entity_ids: Vec<i32>,
}

impl ArrowState {
    fn new() -> Self {
        Self {
            base_damage: BASE_DAMAGE,
            shake_time: 0,
            life: 0,
            in_ground_time: 0,
            pickup: ArrowPickup::Disallowed,
            pickup_item: ItemStack::new(&vanilla_items::ARROW),
            fired_from_weapon: None,
            pierced_entity_ids: Vec::new(),
        }
    }
}

/// An arrow in flight or stuck in a block.
#[entity_behavior(class = "Arrow")]
pub struct ArrowEntity {
    /// Common entity fields (id, uuid, position, etc.).
    base: EntityBase,
    /// Vanilla entity type registered for this implementation.
    entity_type: EntityTypeRef,
    /// Synced data carrying the crit flag, pierce level and in-ground state.
    entity_data: SyncMutex<ArrowEntityData>,
    /// Shared `Projectile` state (owner / left-owner / has-been-shot).
    projectile_base: ProjectileBase,
    /// Server-only arrow state.
    state: SyncMutex<ArrowState>,
}

// SAFETY: This key is owned by Steel and uniquely identifies `ArrowEntity`.
unsafe impl DowncastType for ArrowEntity {
    const TYPE_KEY: DowncastTypeKey = DowncastTypeKey::new("steel:entity/arrow");
}

impl ArrowEntity {
    /// Creates a new arrow with no owner.
    #[must_use]
    pub fn new(entity_type: EntityTypeRef, id: i32, position: DVec3, world: Weak<World>) -> Self {
        Self {
            base: EntityBase::new(id, position, entity_type.dimensions, world),
            entity_type,
            entity_data: SyncMutex::new(ArrowEntityData::new()),
            projectile_base: ProjectileBase::new(),
            state: SyncMutex::new(ArrowState::new()),
        }
    }

    /// Creates an arrow from saved base data.
    #[must_use]
    pub fn from_saved(entity_type: EntityTypeRef, load: EntityBaseLoad) -> Self {
        Self {
            base: EntityBase::from_load(load, entity_type.dimensions),
            entity_type,
            entity_data: SyncMutex::new(ArrowEntityData::new()),
            projectile_base: ProjectileBase::new(),
            state: SyncMutex::new(ArrowState::new()),
        }
    }

    /// Sets the damage the arrow deals at full flight speed.
    pub fn set_base_damage(&self, base_damage: f64) {
        self.state.lock().base_damage = base_damage;
    }

    /// Sets whether this arrow deals extra critical damage.
    pub fn set_crit_arrow(&self, critical: bool) {
        let mut data = self.entity_data.lock();
        let flags = *data.abstract_arrow.id_flags.get();
        let flags = if critical {
            flags | CRIT_FLAG
        } else {
            flags & !CRIT_FLAG
        };
        data.abstract_arrow.id_flags.set(flags);
    }

    /// Returns whether this arrow deals extra critical damage.
    #[must_use]
    pub fn is_crit_arrow(&self) -> bool {
        *self.entity_data.lock().abstract_arrow.id_flags.get() & CRIT_FLAG != 0
    }

    /// Sets how many entities this arrow pierces before stopping.
    pub fn set_pierce_level(&self, pierce_level: i8) {
        self.entity_data
            .lock()
            .abstract_arrow
            .pierce_level
            .set(pierce_level);
    }

    /// Returns how many entities this arrow pierces before stopping.
    #[must_use]
    pub fn pierce_level(&self) -> i8 {
        *self.entity_data.lock().abstract_arrow.pierce_level.get()
    }

    /// Sets whether the arrow may be picked up, and what it yields.
    pub fn set_pickup(&self, pickup: ArrowPickup) {
        self.state.lock().pickup = pickup;
    }

    /// Sets the arrow's owner.
    ///
    /// Mirrors vanilla `AbstractArrow.setOwner`, where taking a player owner is
    /// what makes an arrow pickup-able in the first place.
    pub fn set_arrow_owner(&self, owner: Option<&SharedEntity>) {
        self.set_owner_entity(owner);

        if owner.is_some_and(|owner| owner.as_ref().as_player().is_some()) {
            let mut state = self.state.lock();
            if state.pickup == ArrowPickup::Disallowed {
                state.pickup = ArrowPickup::Allowed;
            }
        }
    }

    /// Sets the stack a player receives when picking this arrow up.
    pub fn set_pickup_item(&self, pickup_item: ItemStack) {
        self.state.lock().pickup_item = pickup_item;
    }

    /// Records the weapon that fired this arrow, for enchantment effects.
    pub fn set_fired_from_weapon(&self, weapon: Option<ItemStack>) {
        self.state.lock().fired_from_weapon = weapon;
    }

    /// Returns whether the arrow is currently stuck in a block.
    #[must_use]
    pub fn is_in_ground(&self) -> bool {
        *self.entity_data.lock().abstract_arrow.in_ground.get()
    }

    fn set_in_ground(&self, in_ground: bool) {
        self.entity_data
            .lock()
            .abstract_arrow
            .in_ground
            .set(in_ground);
    }

    /// Vanilla `AbstractArrow.shouldFall`: the block it was stuck in is gone.
    fn should_fall(&self, world: &Arc<World>) -> bool {
        self.is_in_ground() && !self.has_collision_around(world)
    }

    /// Whether anything solid overlaps the arrow's resting point.
    fn has_collision_around(&self, world: &Arc<World>) -> bool {
        let position = self.position();
        let block_pos = BlockPos::containing(position.x, position.y, position.z);
        !world.get_block_state(block_pos).is_air()
    }

    /// Vanilla `AbstractArrow.startFalling`.
    fn start_falling(&self) {
        self.set_in_ground(false);
        let velocity = self.velocity();
        self.set_velocity(DVec3::new(
            velocity.x * f64::from(rand::random::<f32>()) * 0.2,
            velocity.y * f64::from(rand::random::<f32>()) * 0.2,
            velocity.z * f64::from(rand::random::<f32>()) * 0.2,
        ));
        self.state.lock().life = 0;
    }

    /// Vanilla `AbstractArrow.tickDespawn`.
    fn tick_despawn(&self) {
        let life = {
            let mut state = self.state.lock();
            state.life += 1;
            state.life
        };
        if life >= DESPAWN_TICKS {
            self.set_removed(RemovalReason::Discarded);
        }
    }

    /// Vanilla `AbstractArrow.applyInertia`.
    fn apply_inertia(&self) {
        let inertia = if self.is_in_water() {
            WATER_INERTIA
        } else {
            AIR_DRAG
        };
        self.set_velocity(self.velocity() * inertia);
    }

    /// Damage this arrow deals to `target` right now, vanilla's velocity-scaled
    /// formula with Power and the critical bonus rolled in.
    fn hit_damage(&self, target: &dyn Entity, damage_source: &DamageSource) -> i32 {
        let speed = self.velocity().length();
        let base_damage = {
            let state = self.state.lock();
            match &state.fired_from_weapon {
                Some(weapon) => {
                    let context = EnchantmentDamageContext::new(
                        target.entity_type(),
                        self.get_owner().map(|owner| owner.as_ref().entity_type()),
                        Some(self.entity_type()),
                        damage_source,
                    );
                    f64::from(enchantment_helper::modify_damage(
                        weapon,
                        &context,
                        state.base_damage as f32,
                    ))
                }
                None => state.base_damage,
            }
        };

        let damage = (speed * base_damage).clamp(0.0, f64::from(i32::MAX)).ceil() as i32;
        if !self.is_crit_arrow() {
            return damage;
        }

        let bonus = rand::random_range(0..(damage / 2 + 2));
        damage.saturating_add(bonus)
    }

    /// Vanilla `AbstractArrow.doKnockback`: the punch enchantment's shove.
    fn do_knockback(&self, target: &dyn LivingEntity, damage_source: &DamageSource) {
        let knockback = {
            let state = self.state.lock();
            match &state.fired_from_weapon {
                Some(weapon) => {
                    let context = EnchantmentDamageContext::new(
                        target.entity_type(),
                        self.get_owner().map(|owner| owner.as_ref().entity_type()),
                        Some(self.entity_type()),
                        damage_source,
                    );
                    f64::from(enchantment_helper::modify_knockback(weapon, &context, 0.0))
                }
                None => 0.0,
            }
        };
        if knockback <= 0.0 {
            return;
        }

        let resistance = (1.0 - target.knockback_resistance()).max(0.0);
        let direction = DVec3::new(self.velocity().x, 0.0, self.velocity().z);
        if direction.length_squared() <= 0.0 {
            return;
        }

        let push = direction.normalize() * (knockback * 0.6 * resistance);
        target.push_impulse(DVec3::new(push.x, 0.1, push.z));
    }

    /// Plays the shooter's hit marker for a hit on another player.
    ///
    /// Mirrors the `PLAY_ARROW_HIT_SOUND` game event vanilla sends only to the
    /// shooting player, so nobody else hears their hits.
    fn play_arrow_hit_sound_for_owner(&self, target: &SharedEntity, owner: Option<&dyn Entity>) {
        let Some(owner) = owner.and_then(|owner| owner.as_player()) else {
            return;
        };

        if target.as_ref().as_player().is_none() || self.is_silent() || target.id() == owner.id() {
            return;
        }

        owner.send_packet(CGameEvent {
            event: GameEventType::PlayArrowHitSound,
            data: 0.0,
        });
    }

    /// Vanilla `AbstractArrow.tryPickup`.
    fn try_pickup(&self, player: &Arc<Player>) -> bool {
        let (pickup, mut pickup_item) = {
            let state = self.state.lock();
            (state.pickup, state.pickup_item.clone())
        };

        match pickup {
            ArrowPickup::Disallowed => false,
            ArrowPickup::CreativeOnly => player.has_infinite_materials(),
            ArrowPickup::Allowed => {
                player.inventory.lock().add(&mut pickup_item);
                pickup_item.is_empty()
            }
        }
    }
}

impl Entity for ArrowEntity {
    fn base(&self) -> &EntityBase {
        &self.base
    }

    fn entity_type(&self) -> EntityTypeRef {
        self.entity_type
    }

    fn synced_data(&self) -> Option<&dyn EntitySyncedData> {
        Some(&self.entity_data)
    }

    fn get_default_gravity(&self) -> f64 {
        DEFAULT_GRAVITY
    }

    fn sound_source(&self) -> SoundSource {
        SoundSource::Neutral
    }

    fn attackable(&self) -> bool {
        false
    }

    /// Vanilla `AbstractArrow.tick`.
    fn tick(&self) {
        let Some(world) = self.level() else {
            return;
        };

        self.set_old_position_to_current();
        self.base().set_old_rotation_to_current();

        {
            let mut state = self.state.lock();
            if state.shake_time > 0 {
                state.shake_time -= 1;
            }
        }

        if self.is_in_ground() {
            if self.should_fall(&world) {
                self.start_falling();
            } else {
                self.tick_despawn();
            }

            self.state.lock().in_ground_time += 1;
            return;
        }

        self.state.lock().in_ground_time = 0;
        self.apply_gravity();
        self.apply_inertia();

        let hit = self.get_hit_result_on_move_vector();
        let new_position = match &hit {
            Some(result) => result.location(),
            None => self.position() + self.velocity(),
        };

        if let Err(error) = self.try_set_position(new_position) {
            log::debug!("failed to advance arrow {}: {error}", self.id());
            self.set_removed(RemovalReason::Discarded);
            return;
        }

        self.update_rotation();
        self.apply_effects_from_blocks();
        self.projectile_base_tick();

        if let Some(result) = hit
            && self.is_alive()
            && !self.is_world_change_pending()
        {
            self.hit_target_or_deflect_self(&result);
        }
    }

    fn player_touch(self: Arc<Self>, player: &Arc<Player>) {
        if !self.is_in_ground() || self.state.lock().shake_time > 0 {
            return;
        }

        if self.try_pickup(player) {
            self.set_removed(RemovalReason::Discarded);
        }
    }

    fn hurt(&self, _world: &World, _source: &DamageSource, _amount: f32) -> bool {
        false
    }

    fn save_additional(&self, nbt: &mut NbtCompound) {
        let state = self.state.lock();
        nbt.insert("damage", state.base_damage);
        nbt.insert("life", i16::try_from(state.life).unwrap_or(i16::MAX));
        nbt.insert("shake", i8::try_from(state.shake_time).unwrap_or(i8::MAX));
        nbt.insert("inGround", self.is_in_ground());
        nbt.insert("crit", self.is_crit_arrow());
        nbt.insert("PierceLevel", self.pierce_level());
        nbt.insert(
            "pickup",
            match state.pickup {
                ArrowPickup::Disallowed => 0i8,
                ArrowPickup::Allowed => 1i8,
                ArrowPickup::CreativeOnly => 2i8,
            },
        );
    }

    fn load_additional(&self, nbt: BorrowedNbtCompoundView<'_, '_>) {
        let mut state = self.state.lock();
        if let Some(base_damage) = nbt.get("damage").and_then(|tag| tag.double()) {
            state.base_damage = base_damage;
        }
        if let Some(life) = nbt.get("life").and_then(|tag| tag.short()) {
            state.life = i32::from(life);
        }
        if let Some(shake) = nbt.get("shake").and_then(|tag| tag.byte()) {
            state.shake_time = i32::from(shake);
        }
        state.pickup = match nbt.get("pickup").and_then(|tag| tag.byte()) {
            Some(1) => ArrowPickup::Allowed,
            Some(2) => ArrowPickup::CreativeOnly,
            _ => ArrowPickup::Disallowed,
        };
        drop(state);

        // Vanilla writes these as NBT bytes.
        if let Some(in_ground) = nbt.get("inGround").and_then(|tag| tag.byte()) {
            self.set_in_ground(in_ground != 0);
        }
        if let Some(crit) = nbt.get("crit").and_then(|tag| tag.byte()) {
            self.set_crit_arrow(crit != 0);
        }
        if let Some(pierce_level) = nbt.get("PierceLevel").and_then(|tag| tag.byte()) {
            self.set_pierce_level(pierce_level);
        }
    }
}

impl Projectile for ArrowEntity {
    fn projectile_base(&self) -> &ProjectileBase {
        &self.projectile_base
    }

    /// Vanilla `AbstractArrow.onHitEntity`.
    fn on_hit_entity(&self, entity: &SharedEntity, _location: DVec3) {
        let Some(world) = self.level() else {
            return;
        };

        let owner = self.get_owner();
        let owner_id = owner.as_ref().map_or(self.id(), |owner| owner.id());
        let damage_source = DamageSource::environment(&vanilla_damage_types::ARROW)
            .with_causing_entity(owner_id)
            .with_direct_entity(self.id())
            .with_source_position(self.position());

        let pierce_level = self.pierce_level();
        if pierce_level > 0 {
            let mut state = self.state.lock();
            if state.pierced_entity_ids.len() > pierce_level as usize {
                drop(state);
                self.set_removed(RemovalReason::Discarded);
                return;
            }
            state.pierced_entity_ids.push(entity.id());
        }

        let damage = self.hit_damage(entity.as_ref(), &damage_source);
        if let Some(living_owner) = owner
            .as_ref()
            .and_then(|owner| owner.as_ref().as_living_entity())
        {
            living_owner.set_last_hurt_mob(Some(entity));
        }

        // Endermen teleport away from arrows instead of catching fire or
        // collecting shafts, so vanilla skips both for them.
        let is_enderman = entity.entity_type() == &vanilla_entities::ENDERMAN;

        // A burning arrow sets its target alight, but only if the hit lands:
        // vanilla restores the previous fire on a failed hit.
        let fire_ticks_before_hit = entity.as_ref().remaining_fire_ticks();
        if self.is_on_fire() && !is_enderman {
            let ignite_ticks = FIRE_ARROW_IGNITE_SECONDS * 20;
            if ignite_ticks > fire_ticks_before_hit {
                entity.as_ref().set_remaining_fire_ticks(ignite_ticks);
            }
        }

        let was_hurt = entity.as_ref().hurt(&world, &damage_source, damage as f32);
        if !was_hurt {
            entity
                .as_ref()
                .set_remaining_fire_ticks(fire_ticks_before_hit);
            // Vanilla bounces the arrow off and drops it once it comes to rest.
            self.set_velocity(self.velocity() * DEFLECTED_VELOCITY_SCALE);
            if self.velocity().length_squared() < STALLED_VELOCITY_SQ {
                self.set_removed(RemovalReason::Discarded);
            }
            return;
        }

        if is_enderman {
            return;
        }

        if let Some(living_target) = entity.as_ref().as_living_entity() {
            // A piercing arrow passes through without leaving a shaft behind.
            if pierce_level <= 0 {
                living_target.set_arrow_count(living_target.arrow_count() + 1);
            }

            self.do_knockback(living_target, &damage_source);

            let weapon = self.state.lock().fired_from_weapon.clone();
            if let Some(weapon) = weapon {
                let post_attack_context = EnchantmentPostAttackContext::new(
                    entity.as_ref(),
                    owner.as_deref(),
                    Some(self),
                    &damage_source,
                );
                enchantment_helper::do_post_attack_effects_with_item_source(
                    &world,
                    entity.as_ref(),
                    &weapon,
                    &post_attack_context,
                );
            }

            self.play_arrow_hit_sound_for_owner(entity, owner.as_deref());
        }

        let pitch = 1.2 / (rand::random::<f32>() * 0.2 + 0.9);
        self.play_sound(&sound_events::ENTITY_ARROW_HIT, 1.0, pitch);

        if pierce_level <= 0 {
            self.set_removed(RemovalReason::Discarded);
        }
    }

    /// Vanilla `AbstractArrow.onHitBlock`.
    fn on_hit_block(&self, hit: &ClipHitResult) {
        self.projectile_on_hit_block(hit);

        // Vanilla nudges the arrow back out of the block face it struck so the
        // shaft stays visible.
        let velocity = self.velocity();
        let backoff = DVec3::new(
            velocity.x.signum(),
            velocity.y.signum(),
            velocity.z.signum(),
        ) * BLOCK_HIT_BACKOFF;
        let _ = self.try_set_position(self.position() - backoff);
        self.set_velocity(DVec3::ZERO);

        let pitch = 1.2 / (rand::random::<f32>() * 0.2 + 0.9);
        self.play_sound(&sound_events::ENTITY_ARROW_HIT, 1.0, pitch);

        self.set_in_ground(true);
        self.set_crit_arrow(false);
        self.set_pierce_level(0);

        let mut state = self.state.lock();
        state.shake_time = SHAKE_TICKS;
        state.pierced_entity_ids.clear();
    }

    fn on_hit(&self, hit: &ProjectileHit) {
        self.projectile_on_hit(hit);
    }
}
