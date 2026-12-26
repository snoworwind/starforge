//! The commit unit is one world, including the character at save time and
//! every archived planet. A generation never references mutable side files.
use super::*;
use crate::world::{CHUNK_CELLS, WorldGen};
use starforge_chunk_codec::{decode_rle_u16, encode_rle_u16};
use std::io::Read;
use xxhash_rust::xxh3::xxh3_64;

// Four format bytes followed by the full, little-endian world generation.
const MAGIC: &[u8; 8] = &{
    let [a, b, c, d] = SAVE_VERSION.to_le_bytes();
    [b'S', b'F', b'W', b'D', a, b, c, d]
};
const LIMIT: u64 = 512 * 1024 * 1024;
const MAX_DECODED: usize = 1024 * 1024 * 1024;
type Edits = HashMap<String, Vec<u16>>;

fn groups(data: &mut WorldData) -> Option<Vec<&mut Edits>> {
    if data.v != SAVE_VERSION
        || data.kind != "world"
        || data.machines.len() > 200_000
        || data.current_planet >= 64
        || data.archives.len() > 256
        || crate::data::biome_by_key(&data.biome).key != data.biome
    {
        return None;
    }
    let mut out = vec![&mut data.mods];
    let mut galaxies: Vec<_> = data.archives.iter_mut().collect();
    galaxies.sort_unstable_by_key(|(k, _)| **k);
    for planets in
        std::iter::once(&mut data.visited).chain(galaxies.into_iter().map(|(_, g)| &mut g.planets))
    {
        let mut sorted: Vec<_> = planets.iter_mut().collect();
        sorted.sort_unstable_by_key(|(id, _)| **id);
        for (&id, p) in sorted {
            if id >= 64
                || p.machines.len() > 200_000
                || crate::data::biome_by_key(&p.biome).key != p.biome
            {
                return None;
            }
            out.push(&mut p.mods);
        }
    }
    Some(out)
}
fn key(x: i32, z: i32) -> Option<String> {
    if x.unsigned_abs() > 1_000_000
        || z.unsigned_abs() > 1_000_000
        || crate::cube::tile(x, z) != (x, z, 0)
    {
        return None;
    }
    Some(crate::world::strkey(x, z))
}
fn encode(mut data: WorldData) -> Option<Vec<u8>> {
    let maps: Vec<_> = groups(&mut data)?.into_iter().map(std::mem::take).collect();
    // Exploration is an optimization. Never sacrifice the ability to save
    // player edits when a very large multi-galaxy index fills the header.
    let mut meta = serde_json::to_vec(&data).ok()?;
    if meta.len() as u64 > MAX_SAVE_BYTES {
        data.explored.clear();
        for p in data.visited.values_mut().chain(
            data.archives
                .values_mut()
                .flat_map(|g| g.planets.values_mut()),
        ) {
            p.explored.clear();
        }
        meta = serde_json::to_vec(&data).ok()?;
    }
    if meta.len() as u64 > MAX_SAVE_BYTES {
        return None;
    }
    let mut bytes = MAGIC.to_vec();
    bytes.extend((meta.len() as u32).to_le_bytes());
    bytes.extend(xxh3_64(&meta).to_le_bytes());
    bytes.extend(meta);
    let mut budget = MAX_DECODED;
    for map in maps {
        if map.len() > 200_000 {
            return None;
        }
        bytes.extend((map.len() as u32).to_le_bytes());
        for (name, pairs) in map {
            let (x, z) = name.split_once(',')?;
            let (x, z) = (x.parse().ok()?, z.parse().ok()?);
            if key(x, z)? != name || !WorldGen::valid_runs(&pairs, CHUNK_CELLS) {
                return None;
            }
            budget = budget.checked_sub(pairs.len() * 2)?;
            let frame = encode_rle_u16(&pairs);
            bytes.extend(x.to_le_bytes());
            bytes.extend(z.to_le_bytes());
            bytes.extend((frame.len() as u32).to_le_bytes());
            bytes.extend(frame);
            if bytes.len() + 8 > LIMIT as usize {
                return None;
            }
        }
    }
    bytes.extend(xxh3_64(&bytes).to_le_bytes());
    Some(bytes)
}
fn metadata(mut reader: impl Read) -> Option<Vec<u8>> {
    let mut header = [0; 20];
    reader.read_exact(&mut header).ok()?;
    if &header[..8] != MAGIC {
        return None;
    }
    let len = u32::from_le_bytes(header[8..12].try_into().ok()?) as usize;
    if len > MAX_SAVE_BYTES as usize {
        return None;
    }
    let mut meta = vec![0; len];
    reader.read_exact(&mut meta).ok()?;
    (xxh3_64(&meta).to_le_bytes() == header[12..]).then_some(meta)
}
fn decode(bytes: &[u8], name: &str) -> Option<WorldData> {
    let (mut src, checksum) = bytes.split_at_checked(bytes.len().checked_sub(8)?)?;
    if xxh3_64(src).to_le_bytes() != checksum {
        return None;
    }
    let mut data: WorldData = serde_json::from_slice(&metadata(&mut src)?).ok()?;
    if data.name != name {
        return None;
    }
    if let Some((id, ch)) = data.character.as_ref()
        && (id.is_empty()
            || safe_name(id) != *id
            || ch.world.as_deref() != Some(name)
            || ch.kind != "char"
            || ch.v != SAVE_VERSION)
    {
        return None;
    }
    let mut budget = MAX_DECODED;
    let word = |src: &mut &[u8]| Some(u32::from_le_bytes(src.split_off(..4)?.try_into().ok()?));
    for map in groups(&mut data)? {
        let count = word(&mut src)?;
        if !map.is_empty() || count > 200_000 {
            return None;
        }
        for _ in 0..count {
            let k = key(word(&mut src)? as i32, word(&mut src)? as i32)?;
            let size = word(&mut src)? as usize;
            if !(14..=CHUNK_CELLS * 4 + 14).contains(&size) {
                return None;
            }
            let frame = src.split_off(..size)?;
            // Check expansion size before the codec allocates its output.
            let raw = match frame[5] {
                0 => size - 14,
                1 => u32::from_le_bytes(frame[6..10].try_into().ok()?) as usize,
                _ => return None,
            };
            if raw > CHUNK_CELLS * 4 || raw % 4 != 0 {
                return None;
            }
            budget = budget.checked_sub(raw)?;
            let pairs = decode_rle_u16(frame).ok()?;
            if !WorldGen::valid_runs(&pairs, CHUNK_CELLS) || map.insert(k, pairs).is_some() {
                return None;
            }
        }
    }
    src.is_empty().then_some(data)
}
fn backup(path: &std::path::Path) -> PathBuf {
    path.with_file_name(format!(
        ".{}.bak",
        path.file_name().unwrap().to_string_lossy()
    ))
}
fn read(path: &PathBuf) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bounded_file(path, LIMIT)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= LIMIT).then_some(bytes)
}
pub(super) fn summary(path: &PathBuf) -> Option<WorldHeader> {
    [path, &backup(path)].into_iter().find_map(|file| {
        let summary: WorldHeader =
            serde_json::from_slice(&metadata(bounded_file(file, LIMIT).ok()?)?).ok()?;
        (summary.v == SAVE_VERSION && summary.kind == "world").then_some(summary)
    })
}
pub(super) fn load(path: &PathBuf, name: &str) -> Option<WorldData> {
    if let Some(primary) = read(path).and_then(|b| decode(&b, name)) {
        return Some(primary);
    }
    let mut recovered = decode(&read(&backup(path))?, name)?;
    recovered.recovered = true;
    Some(recovered)
}
pub(super) fn commit(path: &PathBuf, data: WorldData) -> bool {
    use horizon_server_files::durable::write;
    let name = data.name.clone();
    let Some(bytes) = encode(data) else {
        return false;
    };
    if decode(&bytes, &name).is_none() {
        return false;
    }
    let bak = backup(path);
    if let Some(prev) = read(path).filter(|b| decode(b, &name).is_some()) {
        if write(&bak, &prev).is_err() {
            return false;
        }
    } else if occupied(path) {
        // After recovery never rotate a damaged primary over the good copy.
        if read(&bak).and_then(|b| decode(&b, &name)).is_none() {
            return false;
        }
    } else {
        let Some(parent) = path.parent() else {
            return false;
        };
        if std::fs::create_dir_all(parent).is_err() || write(&bak, &bytes).is_err() {
            return false;
        }
    }
    write(path, &bytes).is_ok() && read(path).is_some_and(|stored| stored == bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{data::ids, space::PlanetArchive};
    fn garden() -> WorldData {
        serde_json::from_value(serde_json::json!({
            "v": SAVE_VERSION, "kind":"world","name":"garden","seed":11,"biome":"lush","day_t":0.3,"mods":{},
            "character":["builder",{"v":SAVE_VERSION,"kind":"char","name":"builder","world":"garden",
            "pos":[16.5,511.0,-3.0],"yaw":0,"pitch":0,"stats":[1,2,3,4,5,6,7],"inv":[],
            "hot_idx":0,"credits":15,"difficulty":3,"techs":[]}]
        })).unwrap()
    }
    #[test]
    fn generation_is_consistent_in_header_and_payload() {
        let mut bytes = encode(garden()).unwrap();
        assert_eq!(&bytes[4..8], &SAVE_VERSION.to_le_bytes());
        assert!(decode(&bytes, "garden").is_some());
        bytes[..8].copy_from_slice(b"SFWORLD9");
        assert!(metadata(&bytes[..]).is_none());
        assert!(decode(&bytes, "garden").is_none());
        let mut old = garden();
        old.v -= 1;
        assert!(encode(old).is_none());
        let mut invalid = garden();
        invalid.character.as_mut().unwrap().1.kind = "world".into();
        assert!(decode(&encode(invalid).unwrap(), "garden").is_none());
    }

    #[test]
    fn cold_planet_restores_saved_roofs_in_real_lod_mesh_without_visiting() {
        use bevy::mesh::{Mesh, VertexAttributeValues};
        use bevy::tasks::{AsyncComputeTaskPool, TaskPoolBuilder};
        AsyncComputeTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
        let atlas = crate::textures::Atlas::build();
        let mut data = garden();
        assert!(data.explored.is_empty());
        let mut old = World::new(11, "lush", 3);
        old.ensure_chunk(-2, -3);
        old.set(5, 511, 6, ids::LAMP);
        old.set(-413 * 16 + 5, 511, 6, ids::LAMP);
        data.explored = old.surfaces.history.footprint();
        data.mods = old.serialize_mods();
        let mut other = World::new(11, "lush", 3);
        other.set(5, 488, 6, ids::STONE);
        other.set(-413 * 16 + 5, 488, 6, ids::STONE);
        data.visited.insert(
            1,
            PlanetArchive {
                seed: 11,
                biome: "lush".into(),
                mods: other.serialize_mods(),
                explored: other.surfaces.history.footprint(),
                ..Default::default()
            },
        );
        let bytes = encode(data).unwrap();
        let data = decode(&bytes, "garden").unwrap();
        assert_eq!(data.explored, old.surfaces.history.footprint());
        let archive = &data.visited[&1];
        assert_eq!(archive.explored, other.surfaces.history.footprint());
        for (mods, bits, height) in [
            (&data.mods, &data.explored, 511.),
            (&archive.mods, &archive.explored, 488.),
        ] {
            let mut cold = World::new(11, "lush", 3);
            cold.saved_mods = mods.clone();
            cold.restore_history(bits);
            cold.last_pcx = 40;
            cold.last_pcz = 0;
            let start = std::time::Instant::now();
            while cold.surfaces.snapshot().get(5, 6, 0).is_none() {
                cold.stream_history(false, false);
                assert!(start.elapsed().as_secs() < 10);
                std::thread::yield_now();
            }
            let far_ready = |world: &World| {
                let mut found = false;
                world
                    .surfaces
                    .snapshot()
                    .2
                    .visit(-7, 0, 6, |x, z, _| found |= (x, z) == (-413, 0));
                found
            };
            assert!(!far_ready(&cold));
            while !far_ready(&cold) {
                cold.stream_history(true, false);
                assert!(start.elapsed().as_secs() < 10);
                std::thread::yield_now();
            }
            assert!(cold.chunks.is_empty());
            assert_eq!(cold.serialize_mods(), *mods);
            for level in 0..=6 {
                let key = crate::lod::LodSectionKey {
                    x: if level > 4 { -413i32 >> level } else { 0 },
                    level,
                    ..Default::default()
                };
                let m = crate::lod::build_horizon_tile_meshes(&cold, &atlas, key)
                    .0
                    .unwrap();
                let Some(VertexAttributeValues::Float32x3(p)) =
                    m.attribute(Mesh::ATTRIBUTE_POSITION)
                else {
                    panic!()
                };
                let top = p.iter().map(|v| v[1]).fold(f32::NEG_INFINITY, f32::max);
                assert!((top - height - 0.99).abs() < 0.001, "level {level}: {top}");
            }
        }
    }

    #[test]
    fn builds_and_excavations_survive_multiple_planets_and_cold_resaves() {
        let mut w = World::new(11, "lush", 4);
        w.ensure_chunk(0, -2);
        assert_ne!(w.get(0, 5, -17), ids::AIR);
        w.set(0, 5, -17, ids::AIR);
        w.set(-1, 511, 16, ids::STONE);
        w.set(16, 500, 15, ids::BELT);
        let mut data = garden();
        data.mods = w.serialize_mods();
        assert_eq!(data.mods.len(), 3);
        let mut other = World::new(11, "lush", 4);
        other.set(-1, 511, 16, ids::LAMP);
        let p = PlanetArchive {
            seed: 11,
            biome: "lush".into(),
            mods: other.serialize_mods(),
            ..Default::default()
        };
        data.visited.insert(5, p.clone());
        other.set(-1, 511, 16, ids::AIR);
        data.archives.entry(77).or_default().planets.insert(
            2,
            PlanetArchive {
                mods: other.serialize_mods(),
                ..p
            },
        );
        for _ in 0..3 {
            data = decode(&encode(data).unwrap(), "garden").unwrap();
            assert_eq!(data.visited[&5].mods.len(), 1);
            assert_ne!(data.visited[&5].mods, data.archives[&77].planets[&2].mods);
            assert_eq!(data.archives[&77].planets[&2].mods, other.serialize_mods());
            let mut fresh = World::new(data.seed, &data.biome, 4);
            fresh.saved_mods = data.mods;
            assert_eq!(fresh.serialize_mods(), w.serialize_mods());
            for (x, z) in [(1, 0), (0, -2), (-1, 1)] {
                fresh.ensure_chunk(x, z);
                for dx in 0..16 {
                    for dz in 0..16 {
                        for y in 0..512 {
                            let (a, b) = (x * 16 + dx, z * 16 + dz);
                            assert_eq!(fresh.get(a, y, b), w.get(a, y, b), "{a},{y},{b}");
                        }
                    }
                }
            }
            data.mods = fresh.serialize_mods();
        }
    }
    #[test]
    fn world_menu_and_game_restore_the_same_generation() {
        // Run the production save API in an isolated process. Mutating the
        // save root in this process would race other tests and user files.
        if let Some(dir) = std::env::var_os("STARFORGE_RESTORE_ROOT") {
            return isolated_restore_worker(dir);
        }
        let root = std::env::temp_dir().join(format!(
            "starforge-restore-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "save::snapshot::tests::world_menu_and_game_restore_the_same_generation",
                "--nocapture",
            ])
            .env("STARFORGE_SAVES_DIR", &root)
            .env("STARFORGE_RESTORE_ROOT", &root)
            .output()
            .unwrap();
        let marker = root.join("ok").exists();
        std::fs::remove_dir_all(root).unwrap();
        assert!(
            marker && result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    fn isolated_restore_worker(dir: std::ffi::OsString) {
        assert_eq!(saves_dir(), PathBuf::from(dir));
        assert_eq!(std::fs::read_dir(saves_dir()).unwrap().count(), 0);
        let mut p = Player::new(crate::data::Difficulty::Normal);
        let mut world = World::new(11, "lush", 4);
        let name = "山谷";
        let id = "建造者";
        let mut first = HashMap::new();
        for (credits, block) in [(17, ids::BELT), (42, ids::LAMP)] {
            p.credits = credits;
            world.set(-16, 511, 15, block);
            assert!(save_char(
                &p,
                id,
                Some(name),
                &[],
                &p.appearance,
                0,
                &ShipSave::default(),
                &[],
                0,
                None
            ));
            let d = garden();
            assert!(save_world_full(
                &world,
                name,
                0.5,
                "planet",
                0,
                true,
                11,
                1,
                &d.market,
                &d.stock,
                &d.flags,
                None,
                None,
                None,
                &[],
                None,
                &d.placed,
                None,
                &d.frontier,
                &[],
                &d.visited,
                &d.archives,
                &[],
                &[],
                Some(id)
            ));
            if credits == 17 {
                first = world.serialize_mods();
            }
        }
        assert_eq!(load_world(name).unwrap().mods, world.serialize_mods());
        std::fs::remove_file(world_path(name)).unwrap();
        assert_eq!(
            world_summaries(),
            vec![(name.to_owned(), 11, "lush".to_owned())]
        );
        assert!(validate_new_name(name, false).is_err());
        let saved = load_world(name).unwrap();
        assert!(saved.recovered);
        assert_eq!(saved.mods, first);
        assert_eq!(saved.character.unwrap().1.credits, 17);
        assert_eq!(load_char(id).unwrap().credits, 42);
        std::fs::write(saves_dir().join("ok"), b"ok").unwrap();
    }

    #[test]
    fn corruption_recovers_matching_character_and_builds_or_refuses_overwrite() {
        let dir = std::env::temp_dir().join(format!(
            "starforge-garden-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("garden.world.sfw");
        let mut data = garden();
        let mut w = World::new(11, "lush", 4);
        w.set(0, 511, 0, ids::STONE);
        data.mods = w.serialize_mods();
        assert!(commit(&path, data.clone()));
        let first = read(&path).unwrap();
        assert_eq!(read(&backup(&path)).unwrap(), first);
        w.set(0, 511, 0, ids::LAMP);
        let mut next = data.clone();
        next.mods = w.serialize_mods();
        next.character.as_mut().unwrap().1.credits = 55;
        assert!(commit(&path, next.clone()));
        let mut bytes = read(&path).unwrap();
        assert_eq!(load(&path, "garden").unwrap().mods, next.mods);
        for pairs in [vec![1, 0], vec![0, 1], vec![65535, 300, 65535, 0, 2, 0]] {
            let mut bad = next.clone();
            bad.mods.insert("0,0".into(), pairs);
            assert!(!commit(&path, bad));
            assert_eq!(read(&path).unwrap(), bytes);
        }
        let i = bytes.len() - 10;
        bytes[i] ^= 1;
        for invalid in [&bytes[..], &bytes[..32]] {
            std::fs::write(&path, invalid).unwrap();
            let restored = load(&path, "garden").unwrap();
            assert!(restored.recovered);
            assert_eq!(restored.mods, data.mods);
            assert_eq!(restored.character.unwrap().1.credits, 15);
            assert!(commit(&path, next.clone()));
            assert_eq!(read(&backup(&path)).unwrap(), first);
        }
        std::fs::write(&path, b"broken").unwrap();
        std::fs::write(backup(&path), b"broken").unwrap();
        assert!(load(&path, "garden").is_none());
        assert!(!commit(&path, next));
        assert_eq!(read(&path).unwrap(), b"broken");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
