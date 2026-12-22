# wallpicker

Sélecteur de fonds d'écran **Wallpaper Engine** pour Hyprland, écrit en Rust et GTK4.
Il pilote [linux-wallpaperengine](https://github.com/Almamu/linux-wallpaperengine), qui fait le rendu.

![Onglet Workshop](docs/workshop.png)

- un fond par écran, ou le même partout ;
- parcours du Workshop Steam : recherche, tri, filtres, téléchargement en un clic ;
- retour automatique au fond précédent si un fond fait planter le moteur ;
- couleurs reprises du shell [illogical-impulse](https://github.com/end-4/dots-hyprland) s'il est installé.

## Prérequis

- Arch Linux (ou dérivée) avec **Hyprland** et systemd ;
- **Wallpaper Engine acheté sur Steam** : ses fichiers sont nécessaires au rendu ;
- Steam installé nativement (`~/.local/share/Steam`), pas en Flatpak.

## Installation

### 1. Dépendances

Active le dépôt `multilib` dans `/etc/pacman.conf` (nécessaire pour Steam) :

```ini
[multilib]
Include = /etc/pacman.d/mirrorlist
```

Puis :

```bash
sudo pacman -Syu --needed steam gtk4 jq rust base-devel cmake git
paru -S linux-wallpaperengine-git   # ou yay -S
```

Installe aussi les pilotes Vulkan 64 et 32 bits de ta carte graphique, par exemple
`vulkan-intel lib32-vulkan-intel` ou `vulkan-radeon lib32-vulkan-radeon`.

### 2. Wallpaper Engine

Dans Steam : **Wallpaper Engine → Propriétés → Compatibilité**, force une version de Proton, puis installe-le.
Il n'est pas nécessaire de le lancer.

### 3. wallpicker

```bash
git clone https://github.com/Gashrod1/wallpicker.git
cd wallpicker
./install.sh
```

Tout est installé dans `~/.local`, sans droits root. `~/.local/bin` doit être dans ton `PATH`.

### 4. Hyprland

Configuration Lua (par exemple `~/.config/hypr/custom/*.lua` avec illogical-impulse) :

```lua
-- Raccourci : ouvre ou ferme le sélecteur
hl.bind("SUPER + SHIFT + W", hl.dsp.exec_cmd("$HOME/.local/bin/wallpicker"))

-- Fenêtre flottante et centrée
hl.window_rule({match = {class = "^(local\\.wallpicker)$" }, float = true})
hl.window_rule({match = {class = "^(local\\.wallpicker)$" }, center = true})
hl.window_rule({match = {class = "^(local\\.wallpicker)$" }, size = {"1080", "720"} })

-- Relance les fonds à l'ouverture de session
hl.on("hyprland.start", function ()
    hl.exec_cmd("sleep 3 && $HOME/.local/bin/wallpaper-engine on")
end)
```

Désactive les autres gestionnaires de fond (`hyprpaper`, `swww`, `mpvpaper`…) : ils cacheraient les fonds animés.

## Utilisation

| Action | Commande |
|---|---|
| Ouvrir ou fermer | `Super+Maj+W` |
| Changer d'onglet | `Ctrl+Tab` |
| Effacer la recherche, puis fermer | `Échap` |

Dans **Workshop**, un clic télécharge le fond (et t'y abonne), un second clic l'applique.
Steam doit être lancé et connecté pour cet onglet.

En ligne de commande :

```bash
wallpicker set DP-1 3044659344   # avec retour en arrière si le fond plante ; « all » pour tous les écrans
wallpaper-engine list            # fonds installés
wallpaper-engine on | off
```

Réglages : `~/.config/wallpaper-engine/screens.conf` (`écran=ID`).

## Limites connues

- Les fonds **Web** et **Application** sont exclus du Workshop : ils ne s'affichent pas avec ce moteur.
- Seuls les fonds classés « Everyone » sont proposés.
- Certaines scènes complexes s'affichent mal ou pas du tout.
- Tant que l'onglet Workshop a été ouvert et que l'app tourne, Steam peut t'afficher en jeu sur Wallpaper Engine.
- Pour supprimer un fond, désabonne-toi depuis Steam.

## Dépannage

```bash
systemctl --user status wallpaper-engine
journalctl --user -u wallpaper-engine -e
```

## Désinstallation

```bash
wallpaper-engine off
rm ~/.local/bin/{wallpicker,wallpaper-engine} ~/.local/share/applications/local.wallpicker.desktop
rm -r ~/.local/lib/wallpicker ~/.config/wallpaper-engine
```

Retire aussi les lignes ajoutées à ta configuration Hyprland.

## Licence

[MIT](LICENSE), pour le code de ce dépôt uniquement.

---

Projet non officiel, sans lien avec Wallpaper Engine ni Valve. `libsteam_api.so` appartient à Valve
et provient du crate [steamworks](https://crates.io/crates/steamworks).
