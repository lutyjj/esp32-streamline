{ craneLib, cargoWorkspace }:

# Every test of the core, which holds the rules the device follows.
craneLib.cargoNextest cargoWorkspace.args
