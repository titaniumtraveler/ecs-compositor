return {
  groups = {
    default = {
      "./wayland-protocols/wayland/protocol/wayland.xml",
      "./wayland-protocols/wayland-protocols/stable/xdg-shell/xdg-shell.xml",
      "./wayland-protocols/wlr-protocols/unstable/wlr-layer-shell-unstable-v1.xml",
      "./wayland-protocols/wlr-protocols/unstable/wlr-gamma-control-unstable-v1.xml",
      "./examples/apps/resources/brightness.xml",
    },
    custom = {
      "./wayland-protocols/custom/brightness.xml",
    },
    all = require "telescope-wayland".find_protocols {
      "./wayland-protocols",
    },
  },
  default = "default",
}
