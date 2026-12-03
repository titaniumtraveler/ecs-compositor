use ecs_compositor_codegen::{
    builder::{Dir, Event, Wayland},
    new::ProtocolStore,
};
use std::{error::Error, fs::File, path::PathBuf};

fn main() -> Result<(), Box<dyn Error + 'static>> {
    let out_dir = &std::env::var("OUT_DIR")?;
    Wayland::protocols(protos(out_dir));

    let mut store = ProtocolStore::default();
    store.read_protocols(protos(out_dir))?;
    store.generate(
        File::create([out_dir, "wayland-protocols.rs"].into_iter().collect::<PathBuf>())?,
        true,
    )?;
    Ok(())
}

fn protos(out_dir: &String) -> impl IntoIterator<Item = Event<'_>> {
    Dir::with("../../wayland-protocols", out_dir).dir(
        Dir::with("", "wayland-protocols")
            .dir(
                Dir::new().protocol("wayland/protocol/wayland.xml", "wayland.rs").dir(
                    Dir::with("wayland-protocols/stable", "xdg")
                        .protocol("xdg-shell/xdg-shell.xml", "xdg-shell.rs")
                        .protocol("viewporter/viewporter.xml", "viewporter.rs"),
                ),
            )
            .dir(
                Dir::with("wlr-protocols/unstable", "wlr")
                    .protocol(
                        "wlr-gamma-control-unstable-v1.xml",
                        "wlr-gamma-control-unstable-v1.rs",
                    )
                    .protocol(
                        "wlr-layer-shell-unstable-v1.xml",
                        "wlr-layer-shell-unstable-v1.rs",
                    ),
            )
            .dir(Dir::with("custom", "custom").protocol("brightness.xml", "brightness.rs")),
    )
}
