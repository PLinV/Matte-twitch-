# Twitch pour Matte

**Regarder Twitch sur une box [Matte](https://github.com/RichardDorian/Matte) : les lives, les catégories, tes chaînes suivies et leurs vidéos, lus avec le lecteur du système.**

![En direct : les chaînes les plus regardées, en grille](docs/screenshots/live.png)

> [!WARNING]
> Première version, pas encore essayée sur une vraie box ni contre le vrai Twitch :
> les captures viennent d'un rendu sans box, avec des chaînes inventées.

## Ce qu'elle fait

| | |
|---|---|
| ![Une chaîne en direct : Regarder le live, Suivre, et ses vidéos récentes](docs/screenshots/channel.png) | ![Les catégories, en jaquettes](docs/screenshots/games.png) |
| La page d'une chaîne : son live, Suivre, ses vidéos | Les catégories les plus regardées |
| ![Chaînes suivies : celles en direct d'abord](docs/screenshots/follows.png) | ![Recherche d'une chaîne](docs/screenshots/search.png) |
| Tes chaînes suivies, celles en direct d'abord | Rechercher une chaîne avec le clavier du système |

- **En direct** : les chaînes les plus regardées en ce moment.
- **Catégories** : les jeux et catégories les plus regardés, puis leurs lives.
- **Chaînes suivies** : les chaînes que tu suis, gardées sur la box (pas de compte
  Twitch à connecter), celles en direct en premier.
- **Rechercher** : une chaîne par son nom, ou son adresse twitch.tv.
- **La page d'une chaîne** : Regarder le live, Suivre, et ses vidéos récentes à revoir.

Les lives et les vidéos passent par le lecteur de Matte (HLS, H.264), avec son écran,
ses commandes et son panneau Infos.

### Télécommande

| Touche | Ce qu'elle fait |
|---|---|
| Flèches | Se déplacer ; Gauche revient aux sections |
| OK | Ouvrir une chaîne, une catégorie ; appuyer sur un bouton |
| Lecture | Sur un live : le regarder tout de suite, sans ouvrir la chaîne |
| Retour | Page précédente ; sur les sections, quitte l'appli |

Un lien `twitch:<chaîne>` ou `twitch://channel/<chaîne>` ouvre directement la page de la chaîne.

## Comment elle parle à Twitch

Sans compte : l'appli lit ce que twitch.tv montre à tout le monde, par l'API GraphQL du
lecteur web de Twitch (`gql.twitch.tv`), puis demande le jeton de lecture d'un live ou d'une
vidéo et donne au lecteur la playlist HLS de `usher.ttvnw.net`. C'est ce que font
streamlink et les autres lecteurs tiers. Ce n'est pas l'API officielle (Helix) : Twitch peut
la changer sans prévenir. Le jeton est public et ne dure que quelques minutes. Twitch ne
l'accepte que dans l'adresse, donc il apparaît dans le panneau Infos du lecteur.

## L'appli dans Matte

C'est une appli en bac à sable (décisions 0035 à 0040 de Matte), comme
[Jellyfin](https://github.com/DimMarr/matte-jellyfin) : un conteneur à elle, avec seulement
le réseau (`"permissions": ["network"]`) et son dossier `/data`, où elle garde les chaînes
suivies (`follows.json`). Son interface est en Slint, dessinée avec le système de design de
Matte par le rendu logiciel dans les tampons du shell (`src/platform.rs`, repris de
Jellyfin).

## La compiler

```sh
cargo test
cargo run -- --headless --page live --shot shots/live.png   # captures, sans box
```

`--page` peut valoir `live`, `games`, `follows`, `search`, `channel` ou `game`.

Pour la box, liée statiquement (voir `docs/apps/oci-publishing.md` dans Matte) :

```sh
RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --target x86_64-unknown-linux-gnu
mkdir -p payload/app/bin && cp target/x86_64-unknown-linux-gnu/release/matte-twitch payload/app/bin/
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C payload -cf - . | zstd -19 -o payload.tar.zst
```

La CI (`.github/workflows/ci.yml`) vérifie le format, Clippy et les tests, fait les captures
et construit ce paquet à chaque push.

## La publier

Pas encore fait. Il faut, comme pour Jellyfin :

1. Générer une clé cosign (`cosign generate-key-pair`) et ajouter la clé privée comme secret.
2. Pousser le paquet sur `ghcr.io/plinv/matte-twitch` avec `oras`, le signer avec cosign
   (par digest) et lui donner l'étiquette `latest`.
3. Mettre la clé publique dans `matte-repo.toml` : sur la box, **App Store > Dépôts >
   Ajouter**, taper `PLinV/Matte-twitch-`.

## Licence

GPL-3.0-or-later, comme Matte. Twitch est une marque de Twitch Interactive, Inc. ;
cette appli n'est ni faite ni soutenue par Twitch.
