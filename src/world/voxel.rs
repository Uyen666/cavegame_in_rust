use serde::{Serialize, Deserialize};
use super::registry::{
    BLOCK_DEFINITIONS, BlockDefinition, ToolTier, ToolType, SoundCategory, DropTable, BlockTextureMapping
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[repr(u8)]
pub enum BlockType {
    Air = 0,
    Grass = 1,
    Stone = 2,
    Dirt = 3,
    OakLog = 4,
    OakLeaves = 5,
    Sand = 6,
    Gravel = 7,
    CoalOre = 8,
    IronOre = 9,
    Glass = 10,
    Torch = 11,
    TorchWallN = 12,
    TorchWallS = 13,
    TorchWallE = 14,
    TorchWallW = 15,
    Clay = 16,
    Snow = 17,
    Mud = 18,
    Sandstone = 19,
    SpruceLog = 20,
    SpruceLeaves = 21,
    Ice = 22,
}

impl BlockType {
    /// Converts a serialized `u8` block ID into a `BlockType` via `BLOCK_DEFINITIONS`.
    ///
    /// Returns `BlockType::Air` if `id` is out of bounds for backward/forward safety.
    #[inline(always)]
    pub fn from_u8(id: u8) -> Self {
        BLOCK_DEFINITIONS
            .get(id as usize)
            .map_or(BlockType::Air, |def| def.id)
    }

    #[inline(always)]
    pub fn definition(self) -> &'static BlockDefinition {
        &BLOCK_DEFINITIONS[self as usize]
    }

    #[inline(always)]
    pub fn is_solid(self) -> bool {
        self.definition().is_solid
    }

    #[inline(always)]
    pub fn is_opaque(self) -> bool {
        self.definition().is_opaque
    }

    #[inline(always)]
    pub fn emitted_light(&self) -> u8 {
        self.definition().emitted_light
    }

    #[inline(always)]
    pub fn is_torch(self) -> bool {
        self.definition().is_torch
    }

    /// Returns `true` if this block is a tree trunk log (`OakLog` or `SpruceLog`).
    #[inline(always)]
    pub fn is_log(self) -> bool {
        matches!(self, BlockType::OakLog | BlockType::SpruceLog)
    }

    /// Returns `true` if this block is tree foliage (`OakLeaves` or `SpruceLeaves`).
    #[inline(always)]
    pub fn is_leaves(self) -> bool {
        matches!(self, BlockType::OakLeaves | BlockType::SpruceLeaves)
    }

    #[inline(always)]
    pub fn get_aabb_offsets(self) -> ([f32; 3], [f32; 3]) {
        self.definition().aabb_offsets
    }

    #[inline(always)]
    pub fn name(self) -> &'static str {
        self.definition().name
    }

    #[inline(always)]
    pub fn hardness(self) -> f32 {
        self.definition().hardness
    }

    #[inline(always)]
    pub fn required_tier(self) -> ToolTier {
        self.definition().required_tier
    }

    #[inline(always)]
    pub fn preferred_tool(self) -> ToolType {
        self.definition().preferred_tool
    }

    #[inline(always)]
    #[allow(dead_code)] // 預留供未來音效系統 (方塊敲擊、放置、走動音效) 調用
    pub fn sound_category(self) -> SoundCategory {
        self.definition().sound_category
    }

    #[inline(always)]
    pub fn drop_table(self) -> DropTable {
        self.definition().drop_table
    }

    #[inline(always)]
    pub fn texture_mapping(self) -> BlockTextureMapping {
        self.definition().texture_mapping
    }
}
