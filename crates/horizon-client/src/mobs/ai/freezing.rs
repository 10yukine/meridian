//! `LivingEntity.canFreeze` and the powder-snow test behind it.
use super::{Mob, MobWorld};
use horizon_core::geometry::Vec3;

pub(crate) fn in_powder_snow(m: &Mob, w: &MobWorld) -> bool {
    let b = m.bounds().deflate(Vec3::new(1e-5, 1e-5, 1e-5));
    let (min, max) = (b.min_position(), b.max_position());
    for x in min.x.floor() as i32..=max.x.floor() as i32 {
        for y in min.y.floor() as i32..=max.y.floor() as i32 {
            for z in min.z.floor() as i32..=max.z.floor() as i32 {
                if &*w.facts.get(w.world.block(x, y, z)).name == "minecraft:powder_snow" {
                    return true;
                }
            }
        }
    }
    false
}

/// `LivingEntity.isWearingFreezeImmuneWearables`: any worn armor or body
/// piece in `#minecraft:freeze_immune_wearables`.
pub(crate) fn wearing_freeze_immune_wearables(m: &Mob, w: &MobWorld) -> bool {
    let immune = w
        .items
        .and_then(|i| i.item_tags.get("minecraft:freeze_immune_wearables"));
    wearing_matching_armor(m, |item| immune.is_some_and(|t| t.contains(item)))
}

fn wearing_matching_armor(m: &Mob, mut matches: impl FnMut(&str) -> bool) -> bool {
    // A wolf's armor (its body slot) is `#freeze_immune_wearables`.
    [
        m.extra.body_id(),
        m.extra.head_id(),
        m.extra.slot_id(horizon_items::equipment::CHEST),
        m.extra.slot_id(horizon_items::equipment::LEGS),
        m.extra.slot_id(horizon_items::equipment::FEET),
    ]
    .into_iter()
    .flatten()
    .any(|item| matches(item))
}

/// `LivingEntity.canFreeze`: not a `#freeze_immune_entity_types` mob and no
/// worn piece in `#freeze_immune_wearables`.
pub fn can_freeze(m: &Mob, w: &MobWorld) -> bool {
    // Skeleton.canFreeze: a skeleton never freezes, so powder snow builds no
    // frozen ticks on it and deals it no freeze damage. Only `Skeleton`
    // overrides it: the bogged, parched and wither skeleton extend
    // `AbstractSkeleton` and freeze; the stray is immune through the
    // `#freeze_immune_entity_types` tag below.
    if m.species() == super::Species::Skeleton {
        return false;
    }
    // SulfurCube.canFreeze: a cube carrying a block in its body does not freeze
    // either; without one it takes the tags below like any other mob.
    if m.species() == super::Species::SulfurCube && crate::mobs::sulfur_cube::has_body(m) {
        return false;
    }
    if w.data
        .entity_has("minecraft:freeze_immune_entity_types", &m.kind.id)
    {
        return false;
    }
    !wearing_freeze_immune_wearables(m, w)
}

/// The player's HEAD item belongs to vanilla's gaze disguise tag.
pub fn wears_gaze_disguise(head: Option<&str>, w: &MobWorld) -> bool {
    head.is_some_and(|item| {
        w.items
            .and_then(|items| items.item_tags.get("minecraft:gaze_disguise_equipment"))
            .is_some_and(|tag| tag.contains(item))
    })
}

#[cfg(test)]
mod tests {
    use super::wearing_matching_armor;
    use crate::mobs::{Mob, sensor_scan_tests::kind};
    use horizon_core::geometry::Vec3;

    #[test]
    fn wearing_matching_armor_checks_head_and_body_slots() {
        let is_immune =
            |item: &str| matches!(item, "minecraft:leather_helmet" | "minecraft:leather_horse_armor");
        let mut m = Mob::new(1, kind(), Vec3::ZERO, 0.0);
        assert!(!wearing_matching_armor(&m, is_immune));

        m.extra
            .set_slot_id(horizon_items::equipment::HEAD, Some("minecraft:iron_helmet".into()));
        assert!(!wearing_matching_armor(&m, is_immune));

        m.extra
            .set_slot_id(horizon_items::equipment::HEAD, Some("minecraft:leather_helmet".into()));
        assert!(wearing_matching_armor(&m, is_immune));

        m.extra.set_slot_id(horizon_items::equipment::HEAD, None);
        m.extra.set_body(Some("minecraft:leather_horse_armor".into()));
        assert!(wearing_matching_armor(&m, is_immune));
    }
}
