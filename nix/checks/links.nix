{ linkFarm, testers }:

let
  check =
    site:
    testers.lycheeLinkCheck {
      inherit site;
      relocatable = true;
      # Links to the repository on GitHub resolve in this checkout.
      remap."^https://github\\.com/lutyjj/esp32-streamline/(blob|tree)/mainline" = ../..;
    };
in
linkFarm "streamline-links" {
  repository = check ../..;
  # Home Assistant shows these without the rest of the repository.
  app-documentation = check ../../ha-addon/DOCS.md;
  app-introduction = check ../../ha-addon/README.md;
}
