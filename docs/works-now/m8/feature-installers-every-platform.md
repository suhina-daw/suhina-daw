- **Installers** beside each package (ADR 0042, `docs/releasing.md` › Installers): a Windows
  setup that installs for the user alone into `%LOCALAPPDATA%\Programs\Suhina` with a start menu
  entry and an uninstaller, a macOS disk image to drag `Suhina.app` to Applications, and for
  Linux a deb, an AppImage and a Flatpak. Each registers the `.suhina` type: projects show
  Suhina's icon and open in Suhina, from Finder too. `suhina.exe` has Suhina's icon. The deb and
  the Flatpak are left to the system's updates; an AppImage updates itself from inside Suhina.
