use ecs_compositor_codegen::{builder::Dir, new::ProtocolStore};

fn main() -> syn::Result<()> {
    let mut store = ProtocolStore::default();
    store.read_protocols(wayland())?;

    // store.generate(File::create("../"), true)
    Ok(())
}
fn wayland() -> Dir<'static> {
    Dir::with("../../wayland-protocols", "").protocol("wayland/protocol/wayland.xml", "wayland.rs")
}

#[allow(dead_code)]
fn all_protocols() -> Dir<'static> {
    Dir::with("../../wayland-protocols", "").dir(
        Dir::with("", "wayland-protocols")
            .dir(
                Dir::new().protocol("wayland/protocol/wayland.xml", "wayland.rs").dir(
                    Dir::with("wayland-protocols/stable", "xdg").protocol("xdg-shell/xdg-shell.xml", "xdg-shell.rs"),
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
