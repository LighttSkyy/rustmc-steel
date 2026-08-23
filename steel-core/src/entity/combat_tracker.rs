//! Vanilla `CombatTracker` — the damage log behind death messages.
//!
//! Mirrors `net.minecraft.world.damagesource.CombatTracker` and the
//! `FallLocation` record it uses to pick `death.fell.accident.*` keys.

use steel_registry::blocks::block_state_ext::BlockStateExt as _;
use steel_registry::vanilla_block_tags::BlockTag;
use steel_registry::{vanilla_blocks, vanilla_damage_type_tags};
use steel_utils::BlockStateId;

use super::damage::DamageSource;

/// Ticks of quiet before a non-combat damage log is cleared.
const RESET_DAMAGE_STATUS_TIME: i32 = 100;
/// Ticks of quiet before a combat damage log is cleared.
const RESET_COMBAT_STATUS_TIME: i32 = 300;
/// Vanilla threshold below which a fall is not worth naming in the message.
const SIGNIFICANT_FALL: f32 = 5.0;

/// Where a fatal fall started, for `death.fell.accident.*` messages.
///
/// Mirrors vanilla `FallLocation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallLocation {
    /// No more specific location was recorded.
    Generic,
    /// A ladder or a trapdoor used as one.
    Ladder,
    /// Overworld vines.
    Vines,
    /// Weeping vines and their plant block.
    WeepingVines,
    /// Twisting vines and their plant block.
    TwistingVines,
    /// Scaffolding.
    Scaffolding,
    /// Any other climbable block.
    OtherClimbable,
    /// The victim was in water rather than on a climbable.
    Water,
}

impl FallLocation {
    /// Returns the translation key vanilla uses for this location.
    #[must_use]
    pub const fn language_key(self) -> &'static str {
        match self {
            Self::Generic => "death.fell.accident.generic",
            Self::Ladder => "death.fell.accident.ladder",
            Self::Vines => "death.fell.accident.vines",
            Self::WeepingVines => "death.fell.accident.weeping_vines",
            Self::TwistingVines => "death.fell.accident.twisting_vines",
            Self::Scaffolding => "death.fell.accident.scaffolding",
            Self::OtherClimbable => "death.fell.accident.other_climbable",
            Self::Water => "death.fell.accident.water",
        }
    }

    /// Classifies the climbable block a fall started from.
    ///
    /// Mirrors vanilla `FallLocation.blockToFallLocation`.
    #[must_use]
    pub fn from_block_state(state: BlockStateId) -> Self {
        let block = state.get_block();
        if block == &vanilla_blocks::LADDER || block.has_tag(&BlockTag::TRAPDOORS) {
            Self::Ladder
        } else if block == &vanilla_blocks::VINE {
            Self::Vines
        } else if block == &vanilla_blocks::WEEPING_VINES
            || block == &vanilla_blocks::WEEPING_VINES_PLANT
        {
            Self::WeepingVines
        } else if block == &vanilla_blocks::TWISTING_VINES
            || block == &vanilla_blocks::TWISTING_VINES_PLANT
        {
            Self::TwistingVines
        } else if block == &vanilla_blocks::SCAFFOLDING {
            Self::Scaffolding
        } else {
            Self::OtherClimbable
        }
    }
}

/// One logged hit.
///
/// Mirrors vanilla `CombatEntry`.
#[derive(Debug, Clone)]
pub struct CombatEntry {
    /// What dealt the damage.
    pub source: DamageSource,
    /// Damage that actually landed, after every reduction.
    pub damage: f32,
    /// Where the victim was falling from, if anywhere.
    pub fall_location: Option<FallLocation>,
    /// The fall distance the victim had built up when the hit landed.
    pub fall_distance: f32,
}

/// Everything `record_damage` needs to know about the victim this tick.
#[derive(Debug, Clone, Copy)]
pub struct CombatContext {
    /// The victim's `tickCount`.
    pub tick_count: i32,
    /// Whether the victim is still alive.
    pub alive: bool,
    /// The fall distance the victim has built up.
    pub fall_distance: f32,
    /// Where the victim last climbed or swam, if anywhere.
    pub fall_location: Option<FallLocation>,
    /// Whether the damage came from a living entity (vanilla `shouldEnterCombat`).
    pub source_is_living: bool,
}

/// Which combat callbacks a tracker update asks the entity to run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CombatTransition {
    /// The tracker left combat and cleared its log.
    pub left_combat: bool,
    /// The tracker entered combat on this hit.
    pub entered_combat: bool,
}

/// The rolling damage log a living entity keeps for its death message.
#[derive(Debug, Clone, Default)]
pub struct CombatTracker {
    entries: Vec<CombatEntry>,
    last_damage_time: i32,
    combat_start_time: i32,
    combat_end_time: i32,
    in_combat: bool,
    taking_damage: bool,
}

impl CombatTracker {
    /// Logs one hit, expiring a stale log first.
    ///
    /// Mirrors vanilla `CombatTracker.recordDamage`.
    pub fn record_damage(
        &mut self,
        source: &DamageSource,
        damage: f32,
        context: CombatContext,
    ) -> CombatTransition {
        let mut transition = self.recheck_status(context.tick_count, context.alive);

        self.entries.push(CombatEntry {
            source: source.clone(),
            damage,
            fall_location: context.fall_location,
            fall_distance: context.fall_distance,
        });
        self.last_damage_time = context.tick_count;
        self.taking_damage = true;

        if !self.in_combat && context.alive && context.source_is_living {
            self.in_combat = true;
            self.combat_start_time = context.tick_count;
            self.combat_end_time = self.combat_start_time;
            transition.entered_combat = true;
        }

        transition
    }

    /// Drops the log once the victim died or stopped taking damage.
    ///
    /// Mirrors vanilla `CombatTracker.recheckStatus`.
    pub fn recheck_status(&mut self, tick_count: i32, alive: bool) -> CombatTransition {
        let reset = if self.in_combat {
            RESET_COMBAT_STATUS_TIME
        } else {
            RESET_DAMAGE_STATUS_TIME
        };

        if !self.taking_damage || (alive && tick_count - self.last_damage_time <= reset) {
            return CombatTransition::default();
        }

        let was_in_combat = self.in_combat;
        self.taking_damage = false;
        self.in_combat = false;
        self.combat_end_time = tick_count;
        self.entries.clear();

        CombatTransition {
            left_combat: was_in_combat,
            entered_combat: false,
        }
    }

    /// Returns how long the current (or last) fight lasted, in ticks.
    ///
    /// Mirrors vanilla `CombatTracker.getCombatDuration`.
    #[must_use]
    pub const fn combat_duration(&self, tick_count: i32) -> i32 {
        if self.in_combat {
            tick_count - self.combat_start_time
        } else {
            self.combat_end_time - self.combat_start_time
        }
    }

    /// The logged hits, oldest first.
    #[must_use]
    pub fn entries(&self) -> &[CombatEntry] {
        &self.entries
    }

    /// The final blow, if anything is logged.
    #[must_use]
    pub fn killing_blow(&self) -> Option<&CombatEntry> {
        self.entries.last()
    }

    /// Returns the hit that knocked the victim into its fatal fall.
    ///
    /// Mirrors vanilla `CombatTracker.getMostSignificantFall`.
    #[must_use]
    pub fn most_significant_fall(&self) -> Option<&CombatEntry> {
        let mut result: Option<usize> = None;
        let mut alternative: Option<usize> = None;
        let mut alt_damage = 0.0_f32;
        let mut best_fall = 0.0_f32;

        for (index, entry) in self.entries.iter().enumerate() {
            let is_fake_fall = entry
                .source
                .is(&vanilla_damage_type_tags::DamageTypeTag::ALWAYS_MOST_SIGNIFICANT_FALL);
            let fall_distance = if is_fake_fall {
                f32::MAX
            } else {
                entry.fall_distance
            };

            if (entry
                .source
                .is(&vanilla_damage_type_tags::DamageTypeTag::IS_FALL)
                || is_fake_fall)
                && fall_distance > 0.0
                && (result.is_none() || fall_distance > best_fall)
            {
                result = Some(if index > 0 { index - 1 } else { index });
                best_fall = fall_distance;
            }

            if entry.fall_location.is_some() && (alternative.is_none() || entry.damage > alt_damage)
            {
                alternative = Some(index);
                alt_damage = entry.damage;
            }
        }

        if best_fall > SIGNIFICANT_FALL
            && let Some(index) = result
        {
            return self.entries.get(index);
        }
        if alt_damage > SIGNIFICANT_FALL
            && let Some(index) = alternative
        {
            return self.entries.get(index);
        }
        None
    }
}

#[cfg(test)]
mod tests;
