{ craneLib, coreCrate }:

# Every test of the core, which holds the rules the device follows.
craneLib.cargoNextest coreCrate.args
