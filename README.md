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
- passe les navigateurs et lanceurs en mode éco ;
- augmente la priorité du jeu, s'il n'a pas d'anti-cheat ;
- impose la carte graphique dédiée sur les PC qui en ont deux.

L'alimentation, le mode éco et la priorité reviennent comme avant à la fermeture du jeu. Le choix de la carte graphique reste, et se retire dans l'onglet FPS.

**FPS.** Des réglages Windows ou Linux, tous annulables : la valeur d'origine est sauvegardée avant chaque changement. Chaque réglage indique si son effet est établi, dépend de la configuration, ou n'est pas prouvé.

**Mémoire.** Les programmes les plus gourmands, à fermer proprement depuis l'app, et ceux qui se lancent avec Windows, à couper d'un clic.

**Stockage.** Fichiers temporaires, rapports de plantage, restes de Windows Update, caches des navigateurs et des shaders, corbeille. Rien n'est supprimé sans confirmation.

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
