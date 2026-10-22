{ inputs, src, pname }:
let
  tools = import ./toolchains.nix { inherit inputs; };
  inherit (tools) pkgs mingw;
  vendor = pkgs.rustPlatform.importCargoLock { lockFile = src + /Cargo.lock; };
  bundle = import ./bundle.nix { inherit tools src; };
  build = platform: target:
    let
      windows = platform == "windows";
      apple = target ? arch;
      stdenv = if windows then mingw.stdenv else pkgs.stdenv;
    in stdenv.mkDerivation ({
      inherit src pname;
      version = "0.1.0";
      nativeBuildInputs = [ pkgs.cmake pkgs.ninja pkgs.pkg-config pkgs.python3 tools.rust ];
      buildInputs = pkgs.lib.optionals (platform == "linux") tools.linuxInputs
        ++ pkgs.lib.optionals windows [ mingw.windows.pthreads ];
      dontWrapQtApps = true;
      dontStrip = apple;
      enableParallelBuilding = false;
      CARGO_BUILD_JOBS = "1";
      CMAKE_BUILD_PARALLEL_LEVEL = "1";
      CARGO_NET_OFFLINE = "true";
      HOST_CC = "${pkgs.stdenv.cc}/bin/cc";
      HOST_CXX = "${pkgs.stdenv.cc}/bin/c++";
      preConfigure = ''
        export HOME="$TMPDIR"
        export CARGO_HOME="$TMPDIR/cargo-home"
        mkdir -p "$CARGO_HOME"
        cat > "$CARGO_HOME/config.toml" <<EOF
        [source.crates-io]
        replace-with = "vendored-sources"
        [source.vendored-sources]
        directory = "${vendor}"
        EOF
      '' + pkgs.lib.optionalString apple (tools.macSetup target.arch).setup;
      cmakeFlags = [
        "-DCMAKE_BUILD_TYPE=Release"
        "-DCMAKE_PREFIX_PATH=${target.qt}"
        "-DRUST_PROFILE=release"
        "-DRUST_TARGET=${target.triple}"
      ] ++ pkgs.lib.optionals (platform == "linux") [
        "-DFIAT_STATIC_OPENSSL=OFF"
        "-DOPENSSL_INCLUDE_DIR=${pkgs.openssl.dev}/include"
        "-DOPENSSL_SSL_LIBRARY=${pkgs.openssl.out}/lib/libssl.so"
        "-DOPENSSL_CRYPTO_LIBRARY=${pkgs.openssl.out}/lib/libcrypto.so"
      ] ++ pkgs.lib.optionals apple (tools.macSetup target.arch).flags;
      passthru.rustTarget = target.triple;
    } // bundle {
      inherit platform target;
      plugin = "fiat";
      metadata = "cpp/fiat.json";
    });
  packages = builtins.mapAttrs build tools.targets;
in packages // { default = packages.linux; }
