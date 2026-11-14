{
  description = "Standalone Reckless fiat prices plugin";
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-25.05";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    qt_static = { url = "github:pythcoiner/qt_static/6.6.3"; flake = false; };
    qt_src = { url = "github:qt/qtbase/v6.6.3"; flake = false; };
    qt_svg_src = { url = "github:qt/qtsvg/v6.6.3"; flake = false; };
  };
  outputs = inputs@{ self, ... }: {
    packages.x86_64-linux = import ./nix/packages.nix {
      inherit inputs;
      src = self;
      pname = "silent-fiat";
    };
  };
}
