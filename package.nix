{
  lib,
  rustPlatform,
  pkg-config,
  libpcap,
  zstd,
  perl,
}:

rustPlatform.buildRustPackage {
  pname = "syswatch";
  # Read from Cargo.toml rather than restated here, so it cannot drift.
  version = (lib.importTOML ./Cargo.toml).workspace.package.version;

  # `lib.cleanSource` drops VCS and editor cruft but keeps `target/`, which is
  # multiple GB on any working checkout. Deny-list rather than an explicit
  # fileset: it can only over-include, so a new source file can't silently go
  # missing from the build.
  src = lib.cleanSourceWith {
    src = lib.cleanSource ./.;
    filter =
      path: type:
      let
        base = baseNameOf (toString path);
      in
      !(type == "directory" && (base == "target" || base == ".github"));
  };

  cargoLock = {
    lockFile = ./Cargo.lock;
    # cli-command-kit is a pinned Git revision.
    allowBuiltinFetchGit = true;
  };

  # The workspace's default members: the CLI and its core, without the GUI.
  nativeBuildInputs = [ pkg-config ];

  # nixpkgs' Rust hook asks libgit2-sys for a system libgit2; build the bundled
  # one, which is the version the crate is tested with.
  preBuild = "export LIBGIT2_NO_VENDOR=0";
  preCheck = "export LIBGIT2_NO_VENDOR=0";

  # libpcap comes in through `netwatch-sdk`; nixpkgs' Rust hook asks `zstd-sys`
  # for a system libzstd via pkg-config.
  buildInputs = [
    libpcap
    zstd
  ];

  # A test runs perl as a program that buffers its output into pipes, as nettop does.
  nativeCheckInputs = [ perl ];

  meta = {
    description = "Show which projects and tools use this computer's CPU and memory";
    homepage = "https://github.com/alexgorbatchev/syswatch";
    license = lib.licenses.mit;
    mainProgram = "syswatch";
  };
}
