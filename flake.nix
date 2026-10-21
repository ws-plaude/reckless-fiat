{
  description = "Silent fiat prices plugin";

  inputs.silent.url = "path:../silent";

  outputs = { self, silent }: {
    packages.x86_64-linux = silent.lib.mkPluginPackages {
      src = self;
      pname = "silent-fiat";
      version = "0.1.0";
    };
  };
}
