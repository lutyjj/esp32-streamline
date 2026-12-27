# Forwards `make tools-<verb>` to tools/Makefile. The flake builds and checks the rest.
.PHONY: tools-%
tools-%:
	$(MAKE) -C tools $*
