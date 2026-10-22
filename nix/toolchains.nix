{ inputs }:
let
  inherit (inputs) nixpkgs rust-overlay qt_static qt_src qt_svg_src;
  pkgs = import nixpkgs {
    system = "x86_64-linux";
    overlays = [ rust-overlay.overlays.default ];
    config = { allowUnfree = true; allowUnsupportedSystem = true; };
  };
  qtVersion = "6.6.3";
  linuxInputs = with pkgs; [
    zlib pcre2 double-conversion libb2 openssl libpng libjpeg sqlite
    glib fontconfig freetype harfbuzz dbus at-spi2-core libinput mtdev systemd
    xorg.libX11 xorg.libXext xorg.libXrender xorg.libXi xorg.libXcursor
    xorg.libXrandr xorg.libXinerama xorg.libXfixes xorg.libXcomposite
    xorg.libXdamage xorg.libxcb xorg.xcbutil xorg.xcbutilwm xorg.xcbutilimage
    xorg.xcbutilkeysyms xorg.xcbutilrenderutil xorg.xcbutilcursor
    xorg.libSM xorg.libICE libxkbcommon wayland wayland-protocols
    mesa libGL vulkan-headers vulkan-loader libdrm xorg.libxshmfence
  ];
  linuxBase = pkgs.callPackage "${qt_static}/nix/linux.nix" {
    qt6Source = qt_src;
    inherit qtVersion;
  };
  linuxSvg = (pkgs.callPackage "${qt_static}/nix/qtsvg-linux.nix" {
    qtSvgSource = qt_svg_src;
    qt6Linux = linuxBase;
    inherit qtVersion;
  }).overrideAttrs (old: { buildInputs = old.buildInputs ++ linuxInputs; });
  combine = qtbase: qtsvg: pkgs.callPackage "${qt_static}/nix/combine.nix" {
    inherit qtbase qtsvg;
  };
  mingw = pkgs.pkgsCross.mingwW64;
  windowsBase = pkgs.callPackage "${qt_static}/nix/windows.nix" {
    qt6Source = qt_src;
    qt6HostTools = linuxBase;
    mingwPkgs = mingw;
    inherit qtVersion;
  };
  windowsSvg = pkgs.callPackage "${qt_static}/nix/qtsvg-windows.nix" {
    qtSvgSource = qt_svg_src;
    qt6Linux = linuxBase;
    qt6Windows = windowsBase;
    mingwPkgs = mingw;
    inherit qtVersion;
  };
  windowsQt = pkgs.runCommand "qt6-static-combined-${qtVersion}-windows-indexed" {
    nativeBuildInputs = [ mingw.stdenv.cc.bintools ];
  } ''
    cp -r ${combine windowsBase windowsSvg} $out
    chmod -R u+w $out
    find "$out" -type f -name '*.a' -print0 | xargs -0 -n1 x86_64-w64-mingw32-ranlib
  '';
  xcode = pkgs.darwin.xcode_12_2;
  llvm = pkgs.llvmPackages_18;
  sdk = "${xcode}/Contents/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk";
  macQt = arch:
    let
      base = pkgs.callPackage "${qt_static}/nix/macos.nix" {
        qt6Source = qt_src;
        qt6HostTools = linuxBase;
        targetArch = arch;
        llvmPackages = llvm;
        inherit qtVersion xcode;
      };
      svg = pkgs.callPackage "${qt_static}/nix/qtsvg-macos.nix" {
        qtSvgSource = qt_svg_src;
        qt6Linux = linuxBase;
        qt6Macos = base;
        targetArch = arch;
        llvmPackages = llvm;
        inherit qtVersion xcode;
      };
    in combine base svg;
  macSetup = arch:
    let
      triple = "${arch}-apple-darwin";
      env = builtins.replaceStrings [ "-" ] [ "_" ] triple;
      appleArch = if arch == "aarch64" then "arm64" else arch;
      wrapper = cxx: ''
        #!${pkgs.bash}/bin/bash
        args=()
        skip=0
        for arg in "$@"; do
          if (( skip )); then skip=0; continue; fi
          case "$arg" in
            --target=*|-target=*|--gcc-toolchain=*|--sysroot=*) continue ;;
            --target|-target|--sysroot|-isysroot) skip=1; continue ;;
            *) args+=("$arg") ;;
          esac
        done
        exec ${llvm.clang-unwrapped}/bin/clang${if cxx then "++" else ""} \
          -target ${arch}-apple-macos11.0 -isysroot ${sdk} \
          -isystem ${llvm.clang-unwrapped.lib}/lib/clang/18/include \
          -isystem ${sdk}/usr/include \
          ${pkgs.lib.optionalString cxx "-nostdinc++ -isystem ${llvm.libcxx.dev}/include/c++/v1 -stdlib=libc++"} \
          -mmacosx-version-min=11.0 -fuse-ld=${llvm.lld}/bin/ld64.lld \
          -Wl,-platform_version,macos,11.0,11.0 -Wl,-arch,${appleArch} "''${args[@]}"
      '';
      cc = pkgs.writeScript "cc-${triple}" (wrapper false);
      cxx = pkgs.writeScript "cxx-${triple}" (wrapper true);
      toolchain = pkgs.writeText "${triple}.cmake" ''
        set(CMAKE_SYSTEM_NAME Darwin)
        set(CMAKE_SYSTEM_PROCESSOR ${appleArch})
        set(CMAKE_C_COMPILER ${cc})
        set(CMAKE_CXX_COMPILER ${cxx})
        set(CMAKE_AR ${llvm.llvm}/bin/llvm-ar)
        set(CMAKE_RANLIB ${llvm.llvm}/bin/llvm-ranlib)
        set(CMAKE_OSX_SYSROOT ${sdk})
        set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
        set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
        set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
        set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE NEVER)
        set(CMAKE_TRY_COMPILE_TARGET_TYPE STATIC_LIBRARY)
        set(HAVE_GETTIME ON CACHE BOOL "")
        set(HAVE_SHM_OPEN_SHM_UNLINK ON CACHE BOOL "")
      '';
    in {
      flags = [
        "-DCMAKE_TOOLCHAIN_FILE=${toolchain}"
        "-DCMAKE_OSX_ARCHITECTURES=${appleArch}"
        "-DCMAKE_INSTALL_NAME_TOOL=${llvm.llvm}/bin/llvm-install-name-tool"
        "-DCMAKE_FIND_ROOT_PATH=${macQt arch};${sdk}"
      ];
      setup = ''
        export CC_${env}=${cc}
        export CXX_${env}=${cxx}
        export AR_${env}=${llvm.llvm}/bin/llvm-ar
        export CARGO_TARGET_${pkgs.lib.toUpper env}_LINKER=${cc}
        export SDKROOT=${sdk}
        export AR=${llvm.llvm}/bin/llvm-ar
        export RANLIB=${llvm.llvm}/bin/llvm-ranlib
      '';
    };
in {
  inherit pkgs mingw linuxInputs macSetup qtVersion llvm;
  rust = pkgs.rust-bin.stable.latest.default.override {
    targets = [ "x86_64-unknown-linux-gnu" "x86_64-pc-windows-gnu"
      "aarch64-apple-darwin" "x86_64-apple-darwin" ];
  };
  targets = {
    linux = { qt = combine linuxBase linuxSvg; triple = "x86_64-unknown-linux-gnu"; };
    windows = { qt = windowsQt; triple = "x86_64-pc-windows-gnu"; };
    aarch64-apple-darwin = { qt = macQt "aarch64"; triple = "aarch64-apple-darwin"; arch = "aarch64"; };
    x86_64-apple-darwin = { qt = macQt "x86_64"; triple = "x86_64-apple-darwin"; arch = "x86_64"; };
  };
}
