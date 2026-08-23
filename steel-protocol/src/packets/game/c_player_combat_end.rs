//! Clientbound combat-end packet — tells the client a fight is over.

use steel_macros::{ClientPacket, WriteTo};
use steel_registry::packets::play::C_PLAYER_COMBAT_END;

/// Sent when the player leaves combat, carrying how long the fight lasted.
#[derive(ClientPacket, WriteTo, Clone, Debug)]
#[packet_id(Play = C_PLAYER_COMBAT_END)]
pub struct CPlayerCombatEnd {
    /// Length of the fight, in ticks.
    #[write(as = VarInt)]
    pub duration: i32,
}
