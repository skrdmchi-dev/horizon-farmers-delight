//! Additional Farmer's Delight block mechanics: Skillet, Pies, Feasts, Organic Compost,
//! Rich Soil, Mushroom Colonies, Tomato/Rice crops, Rope, and Tatami.

use super::{ahead, heated, opposite_yaw, placed, set_slot, stack_of, stack_tag, tagged};
use crate::fx;
use crate::glamx::{DVec3, IVec3};
use crate::kinetics::prop;
use crate::plotsrv::{direction_name, with_prop};
use mod_api::{
    BlockEntityPart, BlockPart, BlockState, BlockUpdateFlags, ClientHost, Compound, Hand, Host,
    Identifier, InteractionResult, ItemStack, LevelRef, LivingRef, ParticleOptions, Registrar,
    ServerHost, SoundSource, Tag,
};

const SKILLET: &str = "farmersdelight:skillet";
const SKILLET_DONE: &str = "CookTime";
const SKILLET_TOTAL: &str = "CookTimeTotal";
const SKILLET_ITEM: &str = "CookingItem";
fn flags_all() -> BlockUpdateFlags { BlockUpdateFlags::CLIENTS | BlockUpdateFlags::NEIGHBORS }

pub(super) fn register(r: &mut dyn Registrar) {
    // 1. Skillet (block + BE + 1-slot container)
    let ty = r.block_entity_type(SKILLET).blocks(&[SKILLET]).build();
    let _ = r.block_entity_part(&ty, Skillet);
    let sk_key = r.block_key(SKILLET);
    r.block_container(&sk_key, mod_api::ModContainer {
        slots: 1,
        faces: std::array::from_fn(|_| vec![]),
        inputs: vec![],
        outputs: vec![],
        menu: None,
    });

    // 2. Pies (4)
    for (block_id, slice_id) in [
        ("farmersdelight:apple_pie", "farmersdelight:apple_pie_slice"),
        ("farmersdelight:sweet_berry_cheesecake", "farmersdelight:sweet_berry_cheesecake_slice"),
        ("farmersdelight:chocolate_pie", "farmersdelight:chocolate_pie_slice"),
        ("farmersdelight:pumpkin_pie", "farmersdelight:pumpkin_pie_slice"),
    ] {
        let k = r.block_key(block_id);
        r.block_part(k, Pie { slice: slice_id });
    }

    // 3. Feasts (6)
    for (block_id, serving, needs_bowl, leftovers, max_servings) in [
        ("farmersdelight:roast_chicken_block", "farmersdelight:roast_chicken", true, true, 4),
        ("farmersdelight:stuffed_pumpkin_block", "farmersdelight:stuffed_pumpkin", true, false, 4),
        ("farmersdelight:honey_glazed_ham_block", "farmersdelight:honey_glazed_ham", true, true, 4),
        ("farmersdelight:shepherds_pie_block", "farmersdelight:shepherds_pie", true, true, 4),
        ("farmersdelight:gleaming_salad_block", "farmersdelight:gleaming_salad", true, true, 4),
        ("farmersdelight:rice_roll_medley_block", "", false, true, 8),
    ] {
        let k = r.block_key(block_id);
        r.block_part(k, Feast { serving, needs_bowl, leftovers, max_servings });
    }

    // 4. Organic Compost & Rich Soil & Mushroom Colonies
    let oc = r.block_key("farmersdelight:organic_compost");
    r.block_part(oc, OrganicCompost);
    let rs = r.block_key("farmersdelight:rich_soil");
    r.block_part(rs, RichSoil);
    for (col, mush) in [
        ("farmersdelight:brown_mushroom_colony", "minecraft:brown_mushroom"),
        ("farmersdelight:red_mushroom_colony", "minecraft:red_mushroom"),
    ] {
        let k = r.block_key(col);
        r.block_part(k, MushroomColony { mushroom: mush });
    }

    // 5. Tomatoes & Rice crops
    let bt = r.block_key("farmersdelight:budding_tomatoes");
    r.block_part(bt, BuddingTomato);
    for t in ["farmersdelight:tomatoes", "farmersdelight:tomatoes_on_rope"] {
        let k = r.block_key(t);
        r.block_part(k, TomatoVine);
    }
    let rice = r.block_key("farmersdelight:rice");
    r.block_part(rice, RiceCrop);

    // 6. Rope & Tatami
    let rope = r.block_key("farmersdelight:rope");
    r.block_part(rope, Rope);
    let tatami = r.block_key("farmersdelight:tatami");
    r.block_part(tatami, Facing6Place);
    for mat in ["farmersdelight:full_tatami_mat", "farmersdelight:half_tatami_mat"] {
        let k = r.block_key(mat);
        r.block_part(k, Facing4Place);
    }
}

// ───────────────────────── Skillet ─────────────────────────

fn skillet_recipe(host: &dyn Host, level: LevelRef, stack: &ItemStack) -> Option<(ItemStack, i32)> {
    const KIND: &str = "minecraft:campfire_cooking";
    let one = ItemStack::new(stack.item(), 1)?;
    let found = level.recipe_for(host, &Identifier::parse(KIND).ok()?, &mod_api::RecipeInput::Single(one)).ok()??;
    let id = found.recipe.to_string();
    let orig = host.recipes_of_type(KIND).iter().find(|r| r.id == id).and_then(|r| r.cooking_time).unwrap_or(600) as i32;
    let secs = orig / 20;
    let time = ((secs as f32 * 0.2) as i32 * 20).clamp(60, orig.max(60));
    Some((found.output, time))
}

fn has_tray_below(level: &dyn mod_api::LevelHost, pos: [i32; 3]) -> bool {
    let below = [pos[0], pos[1] - 1, pos[2]];
    level
        .block_state(below)
        .is_some_and(|b| level.block_in_tag(b.block(), "farmersdelight:tray_heat_sources") == Some(true))
}

fn has_tray_below_ticks(level: &dyn mod_api::LevelTicksHost, pos: [i32; 3]) -> bool {
    let below = [pos[0], pos[1] - 1, pos[2]];
    level
        .block_state(below)
        .is_some_and(|b| level.block_in_tag(b.block(), "farmersdelight:tray_heat_sources") == Some(true))
}

struct Skillet;

#[mod_api::horizon_part]
impl BlockPart for Skillet {
    fn state_for_placement(&self, level: &dyn mod_api::LevelHost, e: &mut mod_api::StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        // Exact Farmer's Delight `SkilletBlock.getStateForPlacement`: faces the direction the player looked
        // (`flip = false`) so the handle at +Z in `skillet.json` points straight BACK toward the cook!
        let s = placed(level, e, false)?;
        let pos = [e.context.pos.x, e.context.pos.y, e.context.pos.z];
        let s = with_prop(&s, "support", if has_tray_below(level, pos) { "true" } else { "false" });
        level.block_state_id(&s).map(Some)
    }

    fn update_shape(&self, level: &mut dyn mod_api::LevelTicksHost, e: &mut mod_api::UpdateShapeEvent) -> Option<BlockState> {
        let s = level.state_string(e.state)?;
        let pos = [e.pos.x, e.pos.y, e.pos.z];
        let want = has_tray_below_ticks(level, pos);
        if (prop(&s, "support") == Some("true")) != want {
            return level.block_state_id(&with_prop(&s, "support", if want { "true" } else { "false" }));
        }
        None
    }

    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let level = super::level_of(host, host.dimension())?;
        let be = host.block_entity(level, e.click.pos)?;
        let player = host.player(e.click.player)?;
        let creative = player.is_creative(&*host).unwrap_or(false);
        let held = e.click.stack?.clone();
        if held.count() == 0 {
            return None;
        }
        if be.item_slot(&*host, 0).is_err() {
            set_slot(host, be, 0, None);
        }
        if matches!(be.item_slot(&*host, 0), Ok(Some(_))) {
            return None;
        }
        let (_, time) = skillet_recipe(&*host, level, &held)?;
        let mut one = held.clone();
        let _ = one.set_count(1);
        if !set_slot(host, be, 0, Some(one.clone())) {
            return None;
        }
        let mut c = Compound::new();
        c.insert(SKILLET_DONE.into(), Tag::Int(0));
        c.insert(SKILLET_TOTAL.into(), Tag::Int(time));
        c.insert(SKILLET_ITEM.into(), stack_tag(&*host, Some(&one)));
        let _ = be.merge_data(host, c);
        host.block_entity_sync(e.click.pos);
        if !creative {
            let _ = LivingRef::new(player.entity()).set_hand_item(host, e.click.hand, held.shrink(1));
        }
        let at = (IVec3::from_array(e.click.pos).as_dvec3() + 0.5).to_array();
        crate::sounds::play(host, level, "minecraft:block.lantern.place", at, SoundSource::Blocks, 0.7, 1.0);
        Some(InteractionResult::Success)
    }

    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let level = super::level_of(host, host.dimension())?;
        let be = host.block_entity(level, e.click.pos)?;
        let cur = be.item_slot(&*host, 0).ok()??;
        if !set_slot(host, be, 0, None) {
            return None;
        }
        let mut c = Compound::new();
        c.insert(SKILLET_DONE.into(), Tag::Int(0));
        c.insert(SKILLET_TOTAL.into(), Tag::Int(0));
        c.insert(SKILLET_ITEM.into(), stack_tag(&*host, None));
        let _ = be.merge_data(host, c);
        host.block_entity_sync(e.click.pos);
        let player = host.player(e.click.player)?;
        if !player.is_creative(&*host).unwrap_or(false) {
            let _ = LivingRef::new(player.entity()).set_hand_item(host, Hand::Main, Some(cur));
        }
        Some(InteractionResult::Success)
    }
}

#[mod_api::horizon_part]
impl BlockEntityPart for Skillet {
    fn block_entity_ticks(&self, _: &dyn Host, e: &mut mod_api::BlockEntityTicksEvent<'_>) {
        e.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, e: &mut mod_api::BlockEntityTickEvent<'_>) {
        *e.reply = mod_api::BlockEntityTickReply::Unchanged;
        let dim = host.dimension().to_owned();
        let Some(level) = super::level_of(&*host, &dim) else { return };
        e.entity.items.resize(1, None);
        let synced_item = stack_tag(&*host, e.entity.items[0].as_ref());
        if e.entity.nbt.get(&SKILLET_ITEM.into()).unwrap_or(&Tag::Compound(Compound::new())) != &synced_item {
            e.entity.nbt.insert(SKILLET_ITEM.into(), synced_item);
            host.block_entity_sync(e.pos);
            *e.reply = mod_api::BlockEntityTickReply::Changed;
        }
        let Some(cur) = e.entity.items[0].clone() else { return };
        // Exact `SkilletCooking.fry`: when Hands-On Delight manages this pan by hand, FD's auto-cook stays out!
        if matches!(e.entity.nbt.get(&"HandsOnByHand".into()), Some(Tag::Int(n)) if *n != 0)
            || matches!(e.entity.nbt.get(&"HandsOnByHand".into()), Some(Tag::Byte(b)) if *b != 0)
        {
            return;
        }
        let pos = IVec3::from_array(e.pos);
        if !heated(&*host, level, pos) {
            return;
        }
        let done = match e.entity.nbt.get(&SKILLET_DONE.into()) {
            Some(Tag::Int(n)) => *n,
            _ => 0,
        } + 1;
        let total = match e.entity.nbt.get(&SKILLET_TOTAL.into()) {
            Some(Tag::Int(n)) if *n > 0 => *n,
            _ => skillet_recipe(&*host, level, &cur).map_or(100, |(_, t)| t),
        };
        if done >= total {
            let result = skillet_recipe(&*host, level, &cur).map(|(o, _)| o).unwrap_or(cur);
            e.entity.items[0] = None;
            e.entity.nbt.insert(SKILLET_DONE.into(), Tag::Int(0));
            e.entity.nbt.insert(SKILLET_TOTAL.into(), Tag::Int(0));
            e.entity.nbt.insert(SKILLET_ITEM.into(), stack_tag(&*host, None));
            let p = pos.as_dvec3() + 0.5;
            let _ = level.spawn_item(host, p.x, p.y + 0.3, p.z, result, 10);
            crate::sounds::play(host, level, "farmersdelight:block.skillet.sizzle", p.to_array(), SoundSource::Blocks, 0.5, 1.0);
        } else {
            e.entity.nbt.insert(SKILLET_DONE.into(), Tag::Int(done));
            e.entity.nbt.insert(SKILLET_TOTAL.into(), Tag::Int(total));
            e.entity.nbt.insert(SKILLET_ITEM.into(), stack_tag(&*host, Some(&cur)));
        }
        host.block_entity_sync(e.pos);
        *e.reply = mod_api::BlockEntityTickReply::Changed;
    }

    fn block_entity_update_tag(&self, e: &mut mod_api::BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(
            [SKILLET_ITEM, SKILLET_DONE, SKILLET_TOTAL, "HandsOnByHand"]
                .iter()
                .filter_map(|k| Some(((*k).into(), e.entity.nbt.get(&(*k).into())?.clone())))
                .collect(),
        )
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, e: &mut mod_api::BlockEntityClientTicksEvent<'_>) {
        e.ticks = true;
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, e: &mut mod_api::BlockEntityClientTickEvent<'_>) {
        let total = match e.entity.nbt.get(&SKILLET_TOTAL.into()) {
            Some(Tag::Int(n)) => *n,
            _ => 0,
        };
        if total <= 0 || fx::rand() > 0.12 {
            return;
        }
        if let Some(keys) = crate::pot::KEYS.get() {
            let base = IVec3::from_array(e.pos).as_dvec3();
            let at = [base.x + 0.5 + (fx::rand() - 0.5) * 0.25, base.y + 0.22, base.z + 0.5 + (fx::rand() - 0.5) * 0.25];
            host.add_particle(&ParticleOptions::simple(keys.smoke), at, [0.0, 0.02, 0.0]);
        }
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, e: &mut mod_api::BlockEntitySubmitEvent<'_>) {
        // When Hands-On Delight manages this skillet, its `HandsOnSkilletPart` renders the tossing/searing/flipping 3D item!
        if matches!(e.entity.nbt.get(&"HandsOnByHand".into()), Some(Tag::Int(n)) if *n != 0)
            || matches!(e.entity.nbt.get(&"HandsOnByHand".into()), Some(Tag::Byte(b)) if *b != 0)
        {
            return;
        }
        let Some(state) = host.block_state_string(e.state) else { return };
        let Some(item) = stack_of(host, &e.entity.nbt, SKILLET_ITEM) else { return };
        let yaw = -opposite_yaw(&state);
        let draw = &mut *e.draw;
        draw.still();
        draw.push();
        draw.translate([0.5, 0.09, 0.5]);
        draw.rotate_about([0.0, 1.0, 0.0], yaw, [0.0; 3]);
        draw.rotate_about([1.0, 0.0, 0.0], 90.0, [0.0; 3]);
        draw.scale([0.62; 3]);
        draw.item(&item, mod_api::ItemDisplayContext::Fixed, None, 0);
        draw.pop();
    }
}

// ───────────────────────── Pies ─────────────────────────

struct Pie {
    slice: &'static str,
}

fn spawn_item_by_id(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], id: &str, count: u32) -> bool {
    let Ok(ident) = Identifier::parse(id) else { return false };
    let Some(key) = host.item_key(&ident) else { return false };
    let Some(stack) = ItemStack::new(key, count) else { return false };
    let p = DVec3::new(pos[0] as f64 + 0.5, pos[1] as f64 + 0.3, pos[2] as f64 + 0.5);
    let _ = level.spawn_item(host, p.x, p.y, p.z, stack, 10);
    true
}

#[mod_api::horizon_part]
impl BlockPart for Pie {
    fn state_for_placement(&self, level: &dyn mod_api::LevelHost, e: &mut mod_api::StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let dir = direction_name(ahead(e.context.yaw));
        let s = with_prop(&level.state_string(e.state)?, "facing", dir);
        level.block_state_id(&s).map(Some)
    }

    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let held = e.click.stack?;
        if !tagged(&*host, held, "c:tools/knife") && !tagged(&*host, held, "farmersdelight:tools/knives") {
            return None;
        }
        let s = host.block_state_string(e.state)?;
        let level = super::level_of(host, host.dimension())?;
        let bites = prop(&s, "bites").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        if bites < 3 {
            if let Some(b) = host.block_state_id(&with_prop(&s, "bites", &(bites + 1).to_string())) {
                let _ = level.set_block(host, e.click.pos, b, flags_all());
            }
        } else if let Some(air) = host.block_state_id("minecraft:air") {
            let _ = level.set_block(host, e.click.pos, air, flags_all());
        }
        spawn_item_by_id(host, level, e.click.pos, self.slice, 1);
        let at = (IVec3::from_array(e.click.pos).as_dvec3() + 0.5).to_array();
        crate::sounds::play(host, level, "farmersdelight:block.food.slice", at, SoundSource::Blocks, 0.8, 0.8);
        Some(InteractionResult::Success)
    }

    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let s = host.block_state_string(e.state)?;
        let level = super::level_of(host, host.dimension())?;
        let bites = prop(&s, "bites").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        if bites < 3 {
            if let Some(b) = host.block_state_id(&with_prop(&s, "bites", &(bites + 1).to_string())) {
                let _ = level.set_block(host, e.click.pos, b, flags_all());
            }
        } else if let Some(air) = host.block_state_id("minecraft:air") {
            let _ = level.set_block(host, e.click.pos, air, flags_all());
        }
        let at = (IVec3::from_array(e.click.pos).as_dvec3() + 0.5).to_array();
        crate::sounds::play(host, level, "minecraft:entity.generic.eat", at, SoundSource::Players, 0.8, 0.8);
        Some(InteractionResult::Success)
    }
}

// ───────────────────────── Feasts ─────────────────────────

struct Feast {
    serving: &'static str,
    needs_bowl: bool,
    leftovers: bool,
    max_servings: i32,
}

impl Feast {
    fn serving_for(&self, servings: i32) -> &'static str {
        if !self.serving.is_empty() {
            return self.serving;
        }
        match servings {
            6..=8 => "farmersdelight:kelp_roll_slice",
            3..=5 => "farmersdelight:salmon_roll",
            _ => "farmersdelight:cod_roll",
        }
    }

    fn take(&self, host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], state: BlockState, click: &mod_api::BlockClick<'_>) -> Option<InteractionResult> {
        let s = host.block_state_string(state)?;
        let servings = prop(&s, "servings").and_then(|v| v.parse::<i32>().ok()).unwrap_or(self.max_servings);
        if servings <= 0 {
            let _ = level.destroy_block(host, pos, true, None, true);
            return Some(InteractionResult::Success);
        }
        let player = host.player(click.player)?;
        let creative = player.is_creative(&*host).unwrap_or(false);
        if self.needs_bowl {
            let held = click.stack?;
            if held.item().id(&*host) != "minecraft:bowl" {
                return None;
            }
            if !creative {
                let _ = LivingRef::new(player.entity()).set_hand_item(host, click.hand, held.clone().shrink(1));
            }
        }
        let next = servings - 1;
        if next == 0 && !self.leftovers {
            let _ = level.destroy_block(host, pos, true, None, true);
        } else if let Some(b) = host.block_state_id(&with_prop(&s, "servings", &next.to_string())) {
            let _ = level.set_block(host, pos, b, flags_all());
        }
        spawn_item_by_id(host, level, pos, self.serving_for(servings), 1);
        let at = (IVec3::from_array(pos).as_dvec3() + 0.5).to_array();
        crate::sounds::play(host, level, "farmersdelight:block.food.take_portion", at, SoundSource::Blocks, 1.0, 1.0);
        Some(InteractionResult::Success)
    }
}

#[mod_api::horizon_part]
impl BlockPart for Feast {
    fn state_for_placement(&self, level: &dyn mod_api::LevelHost, e: &mut mod_api::StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let s = placed(level, e, false)?;
        level.block_state_id(&s).map(Some)
    }

    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let level = super::level_of(host, host.dimension())?;
        self.take(host, level, e.click.pos, e.state, &e.click)
    }

    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        if self.needs_bowl {
            let s = host.block_state_string(e.state)?;
            if prop(&s, "servings").and_then(|v| v.parse::<i32>().ok()).unwrap_or(1) > 0 {
                return None;
            }
        }
        let level = super::level_of(host, host.dimension())?;
        self.take(host, level, e.click.pos, e.state, &e.click)
    }
}

// ───────────────────────── Compost, Rich Soil & Mushroom Colonies ─────────────────────────

struct OrganicCompost;

#[mod_api::horizon_part]
impl BlockPart for OrganicCompost {
    fn random_tick(&self, level: &mut dyn mod_api::LevelWriteHost, e: &mut mod_api::RandomTickEvent) -> mod_api::Flow {
        if fx::rand() > 0.15 {
            return mod_api::Flow::Continue;
        }
        let Some(s) = level.state_string(e.state) else { return mod_api::Flow::Continue };
        let stage = prop(&s, "composting").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        let pos = [e.pos.x, e.pos.y, e.pos.z];
        let next = if stage >= 7 {
            "farmersdelight:rich_soil".to_owned()
        } else {
            with_prop(&s, "composting", &(stage + 1).to_string())
        };
        if let Some(b) = level.block_state_id(&next) {
            let _ = level.set_block(pos, b, flags_all());
        }
        mod_api::Flow::Cancel
    }
}

struct RichSoil;

#[mod_api::horizon_part]
impl BlockPart for RichSoil {
    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let held = e.click.stack?;
        if !tagged(&*host, held, "minecraft:hoes") {
            return None;
        }
        let level = super::level_of(host, host.dimension())?;
        let above = [e.click.pos[0], e.click.pos[1] + 1, e.click.pos[2]];
        if level.block_state(&*host, above).and_then(|b| host.block_state_string(b)).is_some_and(|s| s != "minecraft:air") {
            return None;
        }
        let farm = host.block_state_id("farmersdelight:rich_soil_farmland")?;
        let _ = level.set_block(host, e.click.pos, farm, flags_all());
        let at = (IVec3::from_array(e.click.pos).as_dvec3() + 0.5).to_array();
        crate::sounds::play(host, level, "minecraft:item.hoe.till", at, SoundSource::Blocks, 1.0, 1.0);
        Some(InteractionResult::Success)
    }

    fn random_tick(&self, level: &mut dyn mod_api::LevelWriteHost, e: &mut mod_api::RandomTickEvent) -> mod_api::Flow {
        let above = [e.pos.x, e.pos.y + 1, e.pos.z];
        let Some(ab) = level.block_state(above).and_then(|b| level.state_string(b)) else {
            return mod_api::Flow::Continue;
        };
        let target = match ab.as_str() {
            "minecraft:brown_mushroom" => Some("farmersdelight:brown_mushroom_colony"),
            "minecraft:red_mushroom" => Some("farmersdelight:red_mushroom_colony"),
            _ => None,
        };
        if let Some(t) = target.and_then(|id| level.block_state_id(id)) {
            let _ = level.set_block(above, t, flags_all());
        }
        mod_api::Flow::Continue
    }
}

struct MushroomColony {
    mushroom: &'static str,
}

#[mod_api::horizon_part]
impl BlockPart for MushroomColony {
    fn random_tick(&self, level: &mut dyn mod_api::LevelWriteHost, e: &mut mod_api::RandomTickEvent) -> mod_api::Flow {
        if fx::rand() > 0.25 {
            return mod_api::Flow::Continue;
        }
        let Some(s) = level.state_string(e.state) else { return mod_api::Flow::Continue };
        let age = prop(&s, "age").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        if age < 3 {
            let pos = [e.pos.x, e.pos.y, e.pos.z];
            if let Some(b) = level.block_state_id(&with_prop(&s, "age", &(age + 1).to_string())) {
                let _ = level.set_block(pos, b, flags_all());
            }
        }
        mod_api::Flow::Cancel
    }

    fn use_item_on(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let held = e.click.stack?;
        if held.item().id(&*host) != "minecraft:shears" {
            return None;
        }
        let s = host.block_state_string(e.state)?;
        let age = prop(&s, "age").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        if age <= 0 {
            return None;
        }
        let level = super::level_of(host, host.dimension())?;
        if let Some(b) = host.block_state_id(&with_prop(&s, "age", &(age - 1).to_string())) {
            let _ = level.set_block(host, e.click.pos, b, flags_all());
        }
        spawn_item_by_id(host, level, e.click.pos, self.mushroom, 1);
        let at = (IVec3::from_array(e.click.pos).as_dvec3() + 0.5).to_array();
        crate::sounds::play(host, level, "minecraft:entity.mooshroom.shear", at, SoundSource::Blocks, 1.0, 1.0);
        Some(InteractionResult::Success)
    }
}

// ───────────────────────── Tomatoes & Rice ─────────────────────────

struct BuddingTomato;

#[mod_api::horizon_part]
impl BlockPart for BuddingTomato {
    fn random_tick(&self, level: &mut dyn mod_api::LevelWriteHost, e: &mut mod_api::RandomTickEvent) -> mod_api::Flow {
        let Some(s) = level.state_string(e.state) else { return mod_api::Flow::Continue };
        let age = prop(&s, "age").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        if age >= 4 {
            let pos = [e.pos.x, e.pos.y, e.pos.z];
            if let Some(b) = level.block_state_id("farmersdelight:tomatoes[age=0,ropelogged=false]") {
                let _ = level.set_block(pos, b, flags_all());
                return mod_api::Flow::Cancel;
            }
        }
        mod_api::Flow::Continue
    }
}

struct TomatoVine;

#[mod_api::horizon_part]
impl BlockPart for TomatoVine {
    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let s = host.block_state_string(e.state)?;
        let age = prop(&s, "age").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        if age < 3 {
            return None;
        }
        let level = super::level_of(host, host.dimension())?;
        let qty = if fx::rand() < 0.5 { 1 } else { 2 };
        spawn_item_by_id(host, level, e.click.pos, "farmersdelight:tomato", qty);
        if fx::rand() < 0.05 {
            spawn_item_by_id(host, level, e.click.pos, "farmersdelight:rotten_tomato", 1);
        }
        if let Some(b) = host.block_state_id(&with_prop(&s, "age", "0")) {
            let _ = level.set_block(host, e.click.pos, b, BlockUpdateFlags::CLIENTS);
        }
        let at = (IVec3::from_array(e.click.pos).as_dvec3() + 0.5).to_array();
        crate::sounds::play(host, level, "farmersdelight:block.tomatoes.pick_tomatoes", at, SoundSource::Blocks, 1.0, 1.0);
        Some(InteractionResult::Success)
    }
}

struct RiceCrop;

#[mod_api::horizon_part]
impl BlockPart for RiceCrop {
    fn random_tick(&self, level: &mut dyn mod_api::LevelWriteHost, e: &mut mod_api::RandomTickEvent) -> mod_api::Flow {
        let Some(s) = level.state_string(e.state) else { return mod_api::Flow::Continue };
        let age = prop(&s, "age").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        let pos = [e.pos.x, e.pos.y, e.pos.z];
        if age >= 3 {
            let above = [pos[0], pos[1] + 1, pos[2]];
            let empty_above = level.block_state(above).and_then(|b| level.state_string(b)).is_none_or(|a| a == "minecraft:air");
            if empty_above {
                if let Some(pan) = level.block_state_id("farmersdelight:rice_panicles[age=0]") {
                    let _ = level.set_block(above, pan, flags_all());
                }
                if let Some(sup) = level.block_state_id(&with_prop(&s, "supporting", "true")) {
                    let _ = level.set_block(pos, sup, flags_all());
                }
            }
            return mod_api::Flow::Cancel;
        }
        mod_api::Flow::Continue
    }
}

// ───────────────────────── Rope & Tatami ─────────────────────────

struct Rope;

#[mod_api::horizon_part]
impl BlockPart for Rope {
    fn use_without_item(&self, host: &mut dyn ServerHost, e: &mut mod_api::UseWithoutItemEvent<'_>) -> Option<InteractionResult> {
        let player = host.player(e.click.player)?;
        if player.entity().is_shift_key_down(&*host) != Some(true) {
            return None;
        }
        let level = super::level_of(host, host.dimension())?;
        let mut y = e.click.pos[1];
        while y > -64 {
            let below = [e.click.pos[0], y - 1, e.click.pos[2]];
            let is_rope = level
                .block_state(&*host, below)
                .and_then(|b| host.block_state_string(b))
                .is_some_and(|s| s.starts_with("farmersdelight:rope"));
            if is_rope {
                y -= 1;
            } else {
                break;
            }
        }
        let _ = level.destroy_block(host, [e.click.pos[0], y, e.click.pos[2]], true, None, true);
        Some(InteractionResult::Success)
    }
}

struct Facing6Place;

#[mod_api::horizon_part]
impl BlockPart for Facing6Place {
    fn state_for_placement(&self, level: &dyn mod_api::LevelHost, e: &mut mod_api::StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let f = crate::api_compat::vec_of(e.context.face);
        let s = with_prop(&level.state_string(e.state)?, "facing", direction_name(f));
        level.block_state_id(&s).map(Some)
    }
}

struct Facing4Place;

#[mod_api::horizon_part]
impl BlockPart for Facing4Place {
    fn state_for_placement(&self, level: &dyn mod_api::LevelHost, e: &mut mod_api::StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let s = placed(level, e, false)?;
        level.block_state_id(&s).map(Some)
    }
}
