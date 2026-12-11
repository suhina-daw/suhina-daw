- **Installers** beside each package (ADR 0042, `docs/releasing.md` › Installers): a Windows
  setup that installs for the user alone into `%LOCALAPPDATA%\Programs\Suhina`, or for all users
  into Program Files, or into a folder of your choice, with a start menu entry and an
  uninstaller (where Suhina cannot write, an update runs the new setup at the restart), a macOS disk image to drag `Suhina.app` to Applications, and for
  Linux a deb, an AppImage and a Flatpak. Each but the AppImage registers the `.suhina` type:
  projects show Suhina's icon and open in Suhina, from Finder too. `suhina.exe` has Suhina's icon.
  A newer deb or Flatpak is installed by hand, the same way; an AppImage updates itself from inside
  Suhina.
