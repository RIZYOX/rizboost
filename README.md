# RizBoost

Optimiseur PC pour le jeu, sous Windows et Linux, écrit en Rust. Un seul fichier, sans installation.

![Accueil de RizBoost](docs/accueil.png)

## Télécharger

**[Dernière version](https://github.com/RIZYOX/rizboost/releases/latest)**

- Windows 10 / 11 : `rizboost-windows-x86_64.exe`
- Linux : `rizboost-linux-x86_64`, puis `chmod +x rizboost-linux-x86_64`

L'exécutable n'est pas signé : Windows peut afficher « Windows a protégé votre ordinateur ». Vous pouvez comparer son empreinte à `SHA256SUMS.txt` avant de l'ouvrir.

## Ce que fait l'app

**Profils par jeu.** 47 jeux inclus, et vous pouvez ajouter les vôtres. Quand un jeu démarre, RizBoost :

- choisit le plan d'alimentation adapté au processeur (les Ryzen X3D à deux puces gardent le plan Équilibré) ;
- met au ralenti les programmes ouverts en arrière-plan : mode éco du processeur, priorité basse, mémoire cédée en premier. La voix, l'enregistrement, les périphériques et les anti-cheats connus sont épargnés. Le niveau Équilibré se limite aux navigateurs et aux lanceurs ;
- augmente la priorité du jeu, s'il n'a pas d'anti-cheat ;
- impose la carte graphique dédiée sur les PC qui en ont deux.

L'alimentation, l'arrière-plan et la priorité reviennent comme avant à la fermeture du jeu. Le choix de la carte graphique reste, et se retire dans l'onglet FPS.

**FPS.** Des réglages Windows ou Linux, tous annulables : la valeur d'origine est sauvegardée avant chaque changement. Chaque réglage indique si son effet est établi, dépend de la configuration, ou n'est pas prouvé.

**Mémoire.** Les programmes les plus gourmands, à fermer proprement depuis l'app, et ceux qui se lancent avec Windows, à couper d'un clic.

**Stockage.** Tous les disques, avec leur type (NVMe, SSD, disque dur, USB).

- *Nettoyer* : fichiers temporaires, rapports de plantage, caches, corbeilles, restes de Windows. Chaque ligne se déplie pour voir d'où viennent les fichiers, les ouvrir et choisir ce qu'on garde. Rien n'est supprimé sans confirmation.
- *Ce qui prend la place* : la carte de chaque disque, dossier par dossier, et ses plus gros fichiers.
- *Jeux* : taille de chaque jeu, jeux restés après la désinstallation d'Epic, compression Windows réversible. Elle n'est pas proposée pour les jeux avec anti-cheat ou DirectStorage.

![Carte d'un disque](docs/stockage.png)

**Diagnostic.** Écran bloqué à 60 Hz, RAM sans EXPO / XMP, barrette seule : ce qui coûte le plus d'images par seconde se règle souvent hors de Windows.

**Mesurer.** Comparez deux captures CapFrameX, PresentMon ou MangoHud : moyenne, 1 % et 0,1 % les plus lentes.

**Mise à jour automatique.** Les nouvelles versions viennent des releases de ce dépôt. L'empreinte SHA-256 est vérifiée avant le remplacement. Désactivable dans Options.

## Anti-cheat

RizBoost ne modifie jamais le processus d'un jeu protégé (VAC, Vanguard, Easy Anti-Cheat, BattlEye, Ricochet, Javelin...). Il cherche aussi ces anti-cheats dans le dossier des jeux qu'il ne connaît pas. Aucun outil tiers ne peut garantir la politique d'un éditeur : en cas de doute, coupez la détection dans Options.

## Ce que l'app ne fait pas

Pas de « nettoyage de RAM », pas de désactivation de Windows Defender, de Windows Update ou des protections du processeur, pas de fichier d'échange supprimé. L'onglet « Idées reçues » explique pourquoi.

N'attendez pas de miracle : sur un PC déjà bien réglé, le gain est faible. Mesurez.

## Linux

Les réglages système passent par `pkexec`. Le profil d'énergie demande `power-profiles-daemon`. L'app propose aussi une ligne de lancement Steam selon ce qui est installé (GameMode, MangoHud, ntsync). La priorité des processus n'est pas modifiée sous Linux : GameMode s'en charge mieux.

## Sources

- [PC-Tuning](https://github.com/valleyofdoom/PC-Tuning) : minuterie, Mode Jeu, fichier d'échange, méthode de mesure
- [CachyOS-Settings](https://github.com/CachyOS/CachyOS-Settings) et [son wiki](https://wiki.cachyos.org/configuration/general_system_tweaks/) : sysctl, ntsync, split locks
- [EcoQoS](https://devblogs.microsoft.com/performance-diagnostics/introducing-ecoqos/), Microsoft : mode éco des programmes
- [CompactGUI](https://github.com/IridiumIO/CompactGUI) : compression des jeux et ses limites
- [WinUtil](https://github.com/ChrisTitusTech/winutil) : réglages d'arrière-plan de Windows
- [Nettoyage de WinSxS](https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/clean-up-the-winsxs-folder), Microsoft
- [GameMode](https://github.com/FeralInteractive/gamemode)
- [Process Lasso et les anti-cheats](https://bitsum.com/apps/process-lasso/docs/help/anti-cheat/)
- [Coût de l'intégrité de la mémoire](https://www.tomshardware.com/uk/news/windows-vbs-harms-performance-rtx-4090), Tom's Hardware

## Compiler

```
cargo build --release
```

`rizboost --diag` affiche le diagnostic en texte.

Publier une version : changer `version` dans `Cargo.toml`, compléter `CHANGELOG.md`, puis pousser un tag `vX.Y.Z`. GitHub Actions teste, compile et publie.

## Licence

MIT
