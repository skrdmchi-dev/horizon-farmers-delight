//! Farmer's Delight by vectorwing (MIT), commit 44d06e4.
//! Standalone Horizon native mod (zero physblock dependency).

mod board;
mod extras;
mod pot;
mod stove;

use glamx::IVec3;
use mod_api::{
    self, BlockState, Compound, Hooks, Host, HostTransaction, ItemStack, LevelRef, Registrar,
    RegistrationContext, ServerHost, Tag,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) struct Addon;
impl Addon {
    pub(crate) fn on(&self) -> bool { true }
}
pub(crate) const ADDON: Addon = Addon;

pub(crate) mod glamx {
    use std::ops::{Add, Div, Mul, Neg, Sub};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct IVec3 { pub x: i32, pub y: i32, pub z: i32 }
    impl IVec3 {
        pub const ZERO: Self = Self::new(0, 0, 0);
        pub const X: Self = Self::new(1, 0, 0);
        pub const NEG_X: Self = Self::new(-1, 0, 0);
        pub const Y: Self = Self::new(0, 1, 0);
        pub const NEG_Y: Self = Self::new(0, -1, 0);
        pub const Z: Self = Self::new(0, 0, 1);
        pub const NEG_Z: Self = Self::new(0, 0, -1);
        pub const fn new(x: i32, y: i32, z: i32) -> Self { Self { x, y, z } }
        pub const fn from_array(a: [i32; 3]) -> Self { Self::new(a[0], a[1], a[2]) }
        pub const fn to_array(self) -> [i32; 3] { [self.x, self.y, self.z] }
        pub fn as_dvec3(self) -> DVec3 { DVec3::new(self.x as f64, self.y as f64, self.z as f64) }
    }
    impl Add for IVec3 { type Output = Self; fn add(self, r: Self) -> Self { Self::new(self.x + r.x, self.y + r.y, self.z + r.z) } }
    impl Sub for IVec3 { type Output = Self; fn sub(self, r: Self) -> Self { Self::new(self.x - r.x, self.y - r.y, self.z - r.z) } }
    impl Neg for IVec3 { type Output = Self; fn neg(self) -> Self { Self::new(-self.x, -self.y, -self.z) } }
    impl Mul<i32> for IVec3 { type Output = Self; fn mul(self, k: i32) -> Self { Self::new(self.x * k, self.y * k, self.z * k) } }

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct DVec3 { pub x: f64, pub y: f64, pub z: f64 }
    impl DVec3 {
        pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
        pub const fn new(x: f64, y: f64, z: f64) -> Self { Self { x, y, z } }
        pub const fn from_array(a: [f64; 3]) -> Self { Self::new(a[0], a[1], a[2]) }
        pub const fn to_array(self) -> [f64; 3] { [self.x, self.y, self.z] }
        pub fn floor(self) -> Self { Self::new(self.x.floor(), self.y.floor(), self.z.floor()) }
        pub fn as_ivec3(self) -> IVec3 { IVec3::new(self.x as i32, self.y as i32, self.z as i32) }
        pub fn distance_squared(self, o: Self) -> f64 { let d = self - o; d.x * d.x + d.y * d.y + d.z * d.z }
    }
    impl Add for DVec3 { type Output = Self; fn add(self, r: Self) -> Self { Self::new(self.x + r.x, self.y + r.y, self.z + r.z) } }
    impl Add<f64> for DVec3 { type Output = Self; fn add(self, k: f64) -> Self { Self::new(self.x + k, self.y + k, self.z + k) } }
    impl Sub for DVec3 { type Output = Self; fn sub(self, r: Self) -> Self { Self::new(self.x - r.x, self.y - r.y, self.z - r.z) } }
    impl Mul<f64> for DVec3 { type Output = Self; fn mul(self, k: f64) -> Self { Self::new(self.x * k, self.y * k, self.z * k) } }
    impl Div<f64> for DVec3 { type Output = Self; fn div(self, k: f64) -> Self { Self::new(self.x / k, self.y / k, self.z / k) } }
    impl std::ops::Index<usize> for DVec3 {
        type Output = f64;
        fn index(&self, i: usize) -> &f64 { match i { 0 => &self.x, 1 => &self.y, _ => &self.z } }
    }
}

pub(crate) mod cfg {
    pub(crate) struct FloatCfg(f32);
    impl FloatCfg { pub(crate) fn get(&self) -> f32 { self.0 } }
    pub(crate) const FARMERS_FORTUNE_BONUS: FloatCfg = FloatCfg(0.1);
}

pub(crate) mod fx {
    use mod_api::{EntityRef, Host, ItemStack, LevelRef, ParticleKey, ParticleOptions, ServerHost};
    use std::sync::OnceLock;
    pub(crate) static ITEM_PARTICLE: OnceLock<ParticleKey> = OnceLock::new();
    pub(crate) fn rand() -> f64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEED: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
        let mut x = SEED.load(Ordering::Relaxed);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        SEED.store(x, Ordering::Relaxed);
        (x >> 11) as f64 / ((1u64 << 53) as f64)
    }
    pub(crate) fn is_block(host: &dyn Host, stack: &ItemStack) -> bool {
        host.item_block(stack.item()).is_some()
    }
    pub(crate) fn item_options(stack: &ItemStack) -> Option<ParticleOptions> {
        let mut o = ParticleOptions::simple(*ITEM_PARTICLE.get()?);
        o.item_stack = Some(ItemStack::new(stack.item(), 1)?);
        Some(o)
    }
    pub(crate) fn hurt_typed(
        host: &mut dyn ServerHost,
        ent: EntityRef,
        ty: &str,
        fallback: &str,
        amount: f32,
        direct: Option<EntityRef>,
        causing: Option<EntityRef>,
    ) -> Option<bool> {
        let known = host.registry_entry("minecraft:damage_type", ty).is_some();
        ent.hurt(host, if known { ty } else { fallback }, amount, direct, causing)
    }
    pub(crate) fn rule(host: &dyn Host, level: LevelRef, name: &str) -> bool {
        level.game_rules(host).ok().is_none_or(|rules| {
            !rules.iter().any(|(id, v)| {
                id.strip_prefix("minecraft:").unwrap_or(id) == name && matches!(v, mod_api::GameRuleValue::Bool(false))
            })
        })
    }
}

pub(crate) mod kinetics {
    pub(crate) fn prop<'a>(state: &'a str, key: &str) -> Option<&'a str> {
        let rest = state.split_once('[')?.1.strip_suffix(']')?;
        for pair in rest.split(',') {
            if let Some((k, v)) = pair.split_once('=')
                && k == key
            {
                return Some(v);
            }
        }
        None
    }
}

pub(crate) mod plotsrv {
    use crate::glamx::IVec3;
    pub(crate) fn with_prop(state: &str, key: &str, value: &str) -> String {
        let Some((base, rest)) = state.split_once('[') else {
            return format!("{state}[{key}={value}]");
        };
        let inner = rest.strip_suffix(']').unwrap_or(rest);
        let mut found = false;
        let mut parts: Vec<String> = Vec::new();
        for pair in inner.split(',').filter(|s| !s.is_empty()) {
            if let Some((k, _)) = pair.split_once('=')
                && k == key
            {
                parts.push(format!("{key}={value}"));
                found = true;
            } else {
                parts.push(pair.to_owned());
            }
        }
        if !found {
            parts.push(format!("{key}={value}"));
        }
        format!("{base}[{}]", parts.join(","))
    }
    pub(crate) fn direction_name(d: IVec3) -> &'static str {
        match (d.x, d.y, d.z) {
            (0, -1, 0) => "down",
            (0, 1, 0) => "up",
            (0, 0, -1) => "north",
            (0, 0, 1) => "south",
            (-1, 0, 0) => "west",
            _ => "east",
        }
    }
}

pub(crate) mod fluids {
    use crate::glamx::IVec3;
    pub(crate) fn placed_in_water(level: &dyn mod_api::LevelHost, pos: IVec3) -> bool {
        level
            .block_state(pos.to_array())
            .and_then(|b| level.state_string(b))
            .is_some_and(|s| s.starts_with("minecraft:water"))
    }
}

pub(crate) mod sounds {
    use mod_api::{ClientHost, LevelRef, ServerHost, SoundPlay, SoundSource};
    pub(crate) fn play(host: &mut dyn ServerHost, level: LevelRef, sound: &str, at: [f64; 3], source: SoundSource, volume: f32, pitch: f32) {
        let _ = level.play_sound(host, sound, at, source, volume, pitch);
    }
    pub(crate) fn play_local(host: &dyn ClientHost, sound: &str, at: [f64; 3], source: SoundSource, volume: f32, pitch: f32) {
        let s = SoundPlay::at(sound, source, at).with_volume(volume).with_pitch(pitch);
        host.play_local_sound(&s, 0);
    }
}

pub(crate) mod transport {
    use crate::glamx::IVec3;
    use mod_api::{Host, LevelRef};
    pub(crate) fn facing_vec(state: &str) -> Option<IVec3> {
        Some(match crate::kinetics::prop(state, "facing")? {
            "down" => IVec3::NEG_Y,
            "up" => IVec3::Y,
            "north" => IVec3::NEG_Z,
            "south" => IVec3::Z,
            "west" => IVec3::NEG_X,
            "east" => IVec3::X,
            _ => return None,
        })
    }
    pub(crate) fn state_at(host: &dyn Host, level: LevelRef, pos: IVec3) -> String {
        level.block_state(host, pos.to_array()).and_then(|b| host.block_state_string(b)).unwrap_or_default()
    }
}

pub(crate) mod filters {
    use mod_api::{Host, Identifier, ItemStack};
    pub(crate) fn in_tag(host: &dyn Host, stack: &ItemStack, tag: &str) -> bool {
        let Ok(id) = Identifier::parse(tag) else { return false };
        let tags = host.tags();
        tags.key(&id).and_then(|k| tags.is_in_tag(stack.item(), k)).unwrap_or(false)
    }
    pub(crate) fn max_stack(host: &dyn Host, stack: &ItemStack) -> u32 {
        host.max_stack_size(stack.item()).unwrap_or(64).max(1)
    }
}

pub(crate) mod beltinv {
    use mod_api::{ClientHost, ItemKey};
    pub(crate) fn item_is_3d(host: &dyn ClientHost, _id: &str, item: ItemKey) -> bool {
        host.item_block(item).is_some()
    }
}

pub(crate) mod materials {
    pub(crate) fn orb_values(amount: i32) -> impl Iterator<Item = i32> {
        let total = amount.max(0);
        let orbs = if total <= 1 { 1 } else { 5 };
        let per = (total / orbs).max(1);
        (0..orbs).map(move |i| (total - i * per).min(per)).filter(|&v| v > 0)
    }
}

pub(crate) mod package {
    use mod_api::{ItemStack, Tag};
    pub(crate) fn own(stack: &ItemStack, id: &str) -> Option<Tag> {
        stack.components().and_then(|c| c.as_nbt().iter().find(|(k, _)| k.to_string_lossy() == id).map(|(_, v)| v.clone()))
    }
}

pub(crate) mod api_compat {
    use crate::glamx::IVec3;
    pub(crate) fn vec_of(d: mod_api::Direction) -> IVec3 {
        match d {
            mod_api::Direction::Down => IVec3::NEG_Y,
            mod_api::Direction::Up => IVec3::Y,
            mod_api::Direction::North => IVec3::NEG_Z,
            mod_api::Direction::South => IVec3::Z,
            mod_api::Direction::West => IVec3::NEG_X,
            mod_api::Direction::East => IVec3::X,
        }
    }
}

pub(crate) fn level_of(host: &dyn Host, dim: &str) -> Option<LevelRef> {
    host.level(dim)
}

fn ahead(yaw: f32) -> IVec3 {
    let q = ((yaw * 4.0 / 360.0 + 0.5).floor() as i32).rem_euclid(4);
    [IVec3::Z, IVec3::NEG_X, IVec3::NEG_Z, IVec3::X][q as usize]
}

static RECIPE_GEN: AtomicU64 = AtomicU64::new(1);

pub(crate) mod processing {
    use super::RECIPE_GEN;
    use std::sync::atomic::Ordering;
    pub(crate) fn recipe_generation() -> u64 { RECIPE_GEN.load(Ordering::Relaxed) }
}

const WILD: [&str; 7] = ["wild_cabbages", "wild_onions", "wild_tomatoes", "wild_carrots", "wild_potatoes", "wild_beetroots", "sandy_shrub"];

struct Wild;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Wild {
    fn can_survive(&self, level: &dyn mod_api::LevelHost, e: &mut mod_api::CanSurviveEvent) -> Option<bool> {
        let shrub = level.state_string(e.state).is_some_and(|s| s.contains("sandy_shrub"));
        let below = level.block_state([e.pos.x, e.pos.y - 1, e.pos.z])?.block();
        let on = |tag| level.block_in_tag(below, tag) == Some(true);
        Some(on("minecraft:sand") || !shrub && on("minecraft:substrate_overworld"))
    }
}

fn placed(level: &dyn mod_api::LevelHost, e: &mod_api::StateForPlacementEvent<'_>, wet: bool) -> Option<String> {
    let c = &e.context;
    let facing = plotsrv::direction_name(-ahead(c.yaw));
    let s = plotsrv::with_prop(&level.state_string(e.state)?, "facing", facing);
    if !wet {
        return Some(s);
    }
    let water = fluids::placed_in_water(level, IVec3::new(c.pos.x, c.pos.y, c.pos.z));
    Some(plotsrv::with_prop(&s, "waterlogged", if water { "true" } else { "false" }))
}

fn opposite_yaw(state: &str) -> f32 {
    match kinetics::prop(state, "facing") {
        Some("south") => 180.0,
        Some("west") => 270.0,
        Some("east") => 90.0,
        _ => 0.0,
    }
}

fn left_of(state: &str) -> IVec3 {
    let f = transport::facing_vec(state).unwrap_or(IVec3::NEG_Z);
    IVec3::new(f.z, 0, -f.x)
}

fn heated(host: &dyn Host, level: LevelRef, pos: IVec3) -> bool {
    let lit = |b: BlockState| host.block_state_string(b).is_some_and(|s| kinetics::prop(&s, "lit") != Some("false"));
    let is = |b: BlockState, tag: &str| host.block_in_tag(b.block(), tag).unwrap_or(false);
    let Some(below) = level.block_state(host, (pos - IVec3::Y).to_array()) else { return false };
    if is(below, "farmersdelight:heat_sources") {
        return lit(below);
    }
    is(below, "farmersdelight:heat_conductors")
        && level.block_state(host, (pos - IVec3::Y * 2).to_array()).is_some_and(|b| is(b, "farmersdelight:heat_sources") && lit(b))
}

fn tagged(host: &dyn Host, s: &ItemStack, tag: &str) -> bool {
    filters::in_tag(host, s, tag)
}

fn stack_tag(host: &dyn Host, s: Option<&ItemStack>) -> Tag {
    Tag::Compound(s.and_then(|s| s.to_nbt(host)).unwrap_or_default())
}

fn stack_of(host: &dyn Host, c: &Compound, key: &str) -> Option<ItemStack> {
    match c.get(&key.into()) {
        Some(Tag::Compound(c)) if !c.is_empty() => ItemStack::from_nbt(host, c),
        _ => None,
    }
}

fn set_slot(host: &mut dyn ServerHost, be: mod_api::BlockEntityRef, slot: u32, item: Option<ItemStack>) -> bool {
    host.transaction(|h, tx| be.set_item_slot(h, tx, slot, item).map_err(|_| ())).unwrap_or(false)
}

pub(crate) struct Shown {
    pub id: String,
    pub inputs: Vec<mod_api::Ingredient>,
    pub tool: Option<mod_api::Ingredient>,
    pub out: Vec<(ItemStack, f32)>,
    pub sound: Option<String>,
    pub container: Option<ItemStack>,
    pub time: i32,
    pub experience: f32,
}

type Recipe = Shown;

struct Book {
    cooking: Vec<Recipe>,
    cutting: Vec<Recipe>,
}

static BOOK: Mutex<Option<(u64, Arc<Book>)>> = Mutex::new(None);

/// Default serving container for Farmer's Delight meals whose JSON omits `"container"`
/// (upstream FD sets `craftRemainder(Items.BOWL / Items.GLASS_BOTTLE)` in `ModItems.java`).
pub(crate) fn default_meal_container(host: &dyn Host, meal: &ItemStack) -> Option<ItemStack> {
    let id_ident = meal.item().id(host);
    let id = id_ident.as_str();
    let cont_id = match id {
        "farmersdelight:apple_cider"
        | "farmersdelight:hot_cocoa"
        | "farmersdelight:glow_berry_custard"
        | "farmersdelight:melon_juice" => "minecraft:glass_bottle",
        "farmersdelight:baked_cod_stew"
        | "farmersdelight:beef_stew"
        | "farmersdelight:bone_broth"
        | "farmersdelight:chicken_soup"
        | "farmersdelight:cooked_rice"
        | "farmersdelight:dog_food"
        | "farmersdelight:fish_stew"
        | "farmersdelight:fried_rice"
        | "farmersdelight:mushroom_rice"
        | "farmersdelight:noodle_soup"
        | "farmersdelight:onion_soup"
        | "farmersdelight:pasta_with_meatballs"
        | "farmersdelight:pasta_with_mutton_chop"
        | "farmersdelight:pumpkin_soup"
        | "farmersdelight:ratatouille"
        | "farmersdelight:squid_ink_pasta"
        | "farmersdelight:tomato_sauce"
        | "farmersdelight:vegetable_noodles"
        | "farmersdelight:vegetable_soup"
        | "minecraft:beetroot_soup"
        | "minecraft:mushroom_stew"
        | "minecraft:rabbit_stew" => "minecraft:bowl",
        "farmersdelight:stuffed_pumpkin_block" => "minecraft:pumpkin",
        _ => return None,
    };
    let ident = mod_api::Identifier::parse(cont_id).ok()?;
    let key = host.item_key(&ident)?;
    ItemStack::new(key, 1)
}

fn read(host: &dyn Host, r: &mod_api::Recipe) -> Option<Recipe> {
    let j = &r.json;
    let ingredient = |v: &mod_api::serde_json::Value| host.recipe_ingredient(&v.to_string()).ok().flatten();
    let stack = |v: &mod_api::serde_json::Value| host.recipe_result(&v.to_string()).ok().flatten();
    let inputs = j.get("ingredients")?.as_array()?.iter().map(ingredient).collect::<Option<Vec<_>>>()?;
    let out = match j.get("result")? {
        mod_api::serde_json::Value::Array(all) => all
            .iter()
            .map(|r| Some((stack(r.get("item")?)?, r.get("chance").and_then(|c| c.as_f64()).unwrap_or(1.0) as f32)))
            .collect::<Option<Vec<_>>>()?,
        one => vec![(stack(one)?, 1.0)],
    };
    let container = match j.get("container") {
        Some(c) => stack(c),
        None => out
            .first()
            .and_then(|(s, _)| {
                host.item_crafting_remainder(s)
                    .filter(|r| r.count() > 0)
                    .or_else(|| default_meal_container(host, s))
            }),
    };
    Some(Recipe {
        id: r.id.clone(),
        inputs,
        tool: j.get("tool").and_then(ingredient),
        out,
        sound: j.get("sound").and_then(|s| s.get("sound_id")).and_then(|s| s.as_str()).map(str::to_owned),
        container,
        time: j.get("cookingtime").and_then(|t| t.as_i64()).unwrap_or(200) as i32,
        experience: j.get("experience").and_then(|t| t.as_f64()).unwrap_or(0.0) as f32,
    })
}

fn book(host: &dyn Host) -> Arc<Book> {
    let now = processing::recipe_generation();
    let mut g = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, b)) = g.as_ref().filter(|(n, _)| *n == now) {
        return b.clone();
    }
    let all = |kind: &str| host.recipes_of_type(kind).iter().filter_map(|r| read(host, r)).collect::<Vec<_>>();
    let b = Arc::new(Book { cooking: all("farmersdelight:cooking"), cutting: all("farmersdelight:cutting") });
    *g = Some((now, b.clone()));
    b
}

fn all_matched(n: usize, wants: usize, fits: impl Fn(usize, usize) -> bool) -> bool {
    fn place(i: usize, taken: &mut [Option<usize>], tried: &mut [bool], fits: &dyn Fn(usize, usize) -> bool) -> bool {
        for w in 0..taken.len() {
            if tried[w] || !fits(i, w) { continue; }
            tried[w] = true;
            if taken[w].is_none_or(|other| place(other, taken, tried, fits)) {
                taken[w] = Some(i);
                return true;
            }
        }
        false
    }
    let mut taken = vec![None; wants];
    n == wants && (0..n).all(|i| place(i, &mut taken, &mut vec![false; wants], &fits))
}

#[derive(Default)]
struct FarmersDelight;

#[mod_api::horizon_mod]
impl Hooks for FarmersDelight {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        let _ = fx::ITEM_PARTICLE.set(r.particle_key("minecraft:item"));
        board::register(r);
        stove::register(r);
        pot::register(r);
        extras::register(r);
        for kind in ["farmersdelight:cooking", "farmersdelight:cutting"] {
            r.register_recipe_type(kind);
            r.register_raw_recipe_serializer(kind, kind);
        }
        for id in WILD {
            let key = r.block_key(&format!("farmersdelight:{id}"));
            r.block_part(key, Wild);
        }
    }

    fn register_particle_providers(&self, _cx: &RegistrationContext, e: &mut mod_api::RegisterParticleProvidersEvent<'_>) {
        pot::register_particles(e);
    }

    fn component_types(&self, _cx: &RegistrationContext, e: &mut mod_api::ComponentTypesEvent<'_>) {
        pot::component_types(e.types);
    }

    fn menu_slot_take(&self, host: &mut dyn ServerHost, e: &mut mod_api::MenuSlotTakeEvent<'_>) {
        pot::slot_taken(host, e);
    }

    fn server_tick(&self, host: &mut dyn ServerHost, e: &mut mod_api::ServerTickEvent<'_>) {
        if !matches!(e.phase, mod_api::ServerTickPhase::ServerTickStart { .. }) {
            return;
        }
        let Some(effect) = host.effect_key("farmersdelight:nourishment") else { return };
        for p in host.players().server_players() {
            let living = mod_api::LivingRef::new(p.entity());
            if living.effect(&*host, effect).is_none() { continue; }
            let (Some(food), Some(level)) = (p.food(&*host), p.entity().level(&*host)) else { continue };
            let hurt = living.health(&*host).zip(living.max_health(&*host)).is_some_and(|(h, m)| h > 0.0 && h < m);
            if !(food.saturation > 0.0 && hurt && fx::rule(&*host, level, "natural_health_regeneration")) {
                let _ = p.set_exhaustion(host, 0.0);
            }
        }
    }

    fn server_stopping(&self, _host: &mut dyn ServerHost, _e: &mut mod_api::ServerStoppingEvent) {
        RECIPE_GEN.fetch_add(1, Ordering::Relaxed);
        *BOOK.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
