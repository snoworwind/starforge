//! G01 structures: stable plans, labeled random streams, real AABB queries and
//! a bounded plan cache.
//!
//! Layouts share the seeded cell streams. Plans include roads and eaves.

mod plan;
mod query;

#[allow(unused_imports)]
pub use plan::{
    GENERATOR_SEARCH_MARGINS, GENERATOR_VERSION_LEGACY, LEGACY_LIMITS, LEGACY_QUERY_MARGIN,
    LegacyLayout, PlanAabb, PlanAnchor, PlanIssue, PlanLimits, PlanModule, PlanStats,
    STRUCTURE_PLAN_SCHEMA_VERSION, STRUCTURE_STREAMS, StreamSeeds, StructureId, StructureKind,
    StructurePlan, StructureStream, estimate_voxel_writes, plan_search_margin, ruin_module_kind,
};
#[allow(unused_imports)]
pub use query::{
    CellRange, DEFAULT_PLAN_CACHE_CAPACITY, PlanCache, PlanCacheStats, cell_range_for_rect,
};
