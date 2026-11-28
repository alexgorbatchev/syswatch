{
  lib,
  rustPlatform,
  pkg-config,
  libpcap,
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

  # libgit2-sys builds its bundled libgit2; nixpkgs' hook asks for a system one.
  env.LIBGIT2_NO_VENDOR = "0";

  # libpcap comes in through `netwatch-sdk`.
  buildInputs = [ libpcap ];

  meta = {
    description = "Show which projects and tools use this computer's CPU and memory";
    homepage = "https://github.com/alexgorbatchev/syswatch";
    license = lib.licenses.mit;
    mainProgram = "syswatch";
  };
}
