//! One retained glTF per file. In Bevy 0.20 loading a labelled path can
//! force a second import of the entire GLB. Only load the root and look
//! up the subassets the importer has already registered. Keeping the root
//! alive also keeps unbound labels available during boarding and reloads.
use super::*;
use bevy::gltf::Gltf;

type Binding = (Mesh3d, Option<MeshMaterial3d<StandardMaterial>>);

#[derive(Default)]
pub(super) struct Model {
    pub file: Handle<Gltf>,
    pub bound: bool,
}

impl Model {
    pub fn load(server: &AssetServer, path: impl Into<bevy::asset::AssetPath<'static>>) -> Self {
        Self {
            file: server.load(path),
            bound: false,
        }
    }

    /// Collect a whole assembly before publishing a single handle. Compact
    /// proxies have no embedded finishes. Glazing and five cabin parts use an
    /// ExtendedMaterial, and the other overrides belong to the paint job.
    pub fn resolve(
        &mut self,
        server: &AssetServer,
        full: bool,
        slots: impl Iterator<Item = usize>,
    ) -> Option<Vec<Binding>> {
        if self.bound || !server.is_loaded(self.file.id()) {
            return None;
        }
        let path = self.file.path()?;
        let parts = slots
            .map(|primitive| {
                let label = GltfAssetLabel::Primitive { mesh: 0, primitive };
                let mesh = server.get_handle::<Mesh>(label.from_asset(path.clone()))?;
                if !server.is_loaded(mesh.id()) {
                    return None;
                }
                let material =
                    if full && matches!(primitive, 0 | 2 | 3 | GEAR | 9 | PLATFORM..=DOOR_AFT) {
                        let label = format!("Material{}/std", material_slot(primitive));
                        let handle = server
                            .get_handle::<StandardMaterial>(path.clone().with_label(label))?;
                        if !server.is_loaded(handle.id()) {
                            return None;
                        }
                        Some(MeshMaterial3d(handle))
                    } else {
                        None
                    };
                Some((Mesh3d(mesh), material))
            })
            .collect::<Option<Vec<_>>>()?;
        self.bound = true;
        Some(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_assemblies_never_request_individual_labels() {
        // A headless server with no glTF loader keeps both assemblies
        // unresolved, even if several players ask for the same class.
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Gltf>()
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>();
        let server = app.world().resource::<AssetServer>();
        for path in MODELS {
            let mut local = Model::load(server, path);
            let mut remote = Model::load(server, path);
            let mut proxy = Model::load(server, distant(path));
            assert_eq!(local.file, remote.file);
            assert_ne!(local.file, proxy.file);
            assert_eq!(local.file.path().unwrap().label(), None);
            for _ in 0..3 {
                assert!(local.resolve(server, true, 0..PRIMITIVES).is_none());
                assert!(remote.resolve(server, true, SHELL.into_iter()).is_none());
                assert!(proxy.resolve(server, false, 0..11).is_none());
            }
            assert!(!local.bound && !remote.bound && !proxy.bound);
            for path in [path.to_owned(), distant(path)] {
                assert!(
                    server
                        .get_handle::<Mesh>(format!("{path}#Mesh0/Primitive0"))
                        .is_none()
                );
                assert!(
                    server
                        .get_handle::<StandardMaterial>(format!("{path}#Material0/std"))
                        .is_none()
                );
            }
        }
    }
}
