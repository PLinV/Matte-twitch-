# Twitch pour Matte

[In English](README.md)

**Regarder Twitch sur une box [Matte](https://github.com/RichardDorian/Matte) : les lives, les catégories, tes chaînes suivies, leurs vidéos et leurs clips, lus avec le lecteur du système.**

![L'accueil : tes chaînes en grands cercles, celles en direct cerclées de rouge, et Reprendre, Lives populaires, Catégories, Rechercher en dessous](docs/screenshots/home.png)

> [!WARNING]
> Essayée contre le vrai Twitch et dans la VM QEMU de Matte, pas encore sur une vraie box.
> Elle a besoin de changements du lecteur de Matte qui n'y sont pas encore (voir plus bas).
> Les captures viennent d'un rendu sans box, avec des chaînes inventées. Voir aussi les
> [limites connues](#limites-connues).

## L'installer

Sur la box : **App Store > la roue en haut à droite > Add a repository**, taper
`plinv/matte-twitch-` (avec le tiret à la fin) et valider. Twitch apparaît alors dans l'App Store :
l'ouvrir, puis **Install**.

## Ce qu'elle fait

| | |
|---|---|
| ![Lives populaires : le live sélectionné en grand avec son image, les rangées de lives en dessous](docs/screenshots/live.png) | ![La page d'une chaîne en direct : son live en grand, Regarder le live, Suivre, ses vidéos](docs/screenshots/channel.png) |
| Lives populaires : le live sélectionné en grand, des rangées par catégorie | La page d'une chaîne : son live, Suivre, ses vidéos |
| ![Les catégories : la jaquette de la catégorie sélectionnée, les rangées de jaquettes](docs/screenshots/games.png) | ![Une rangée plus bas : le bandeau suit la sélection](docs/screenshots/live-row.png) |
| Les catégories | Le bandeau suit la sélection, rangée après rangée |
| ![La page Reprendre : la vidéo sélectionnée en grand avec l'endroit où elle reprend, et une barre de progression sur chaque carte](docs/screenshots/resume.png) | ![Une catégorie : le bouton Langue au-dessus de ses lives](docs/screenshots/game.png) |
| Reprendre : les vidéos commencées, avec leur progression | Une catégorie, avec le choix de la langue de ses lives |

L'accueil reprend l'esprit de l'écran "Qui regarde ?" de l'appli Jellyfin : une lumière
douce venue du haut, un grand titre, de grands cercles et des boutons en pilule. Les autres
pages se parcourent comme une appli de streaming : ce qui est sélectionné s'affiche en grand
en haut (son image en fond, son titre, sa chaîne, ses spectateurs) et des rangées de cartes
défilent en dessous.

- **L'accueil** : les chaînes que tu suis en grands cercles (cerclées de rouge quand elles
  sont en direct, celles-là d'abord), "Ajouter une chaîne", puis des boutons :
  Reprendre (quand une vidéo est commencée), Lives populaires, Catégories, Rechercher. Les chaînes suivies sont gardées sur la box,
  sans compte Twitch. Une chaîne que Twitch ne connaît plus (renommée, fermée) reste là,
  marquée "Introuvable" : sa page permet de ne plus la suivre.
- **Reprendre** : les vidéos commencées, la dernière regardée d'abord, avec une barre qui dit où
  on en est. Les dix dernières sont aussi dans une rangée "Reprendre" sur l'accueil de Matte :
  OK dessus relance la vidéo directement.
- **Lives populaires** : le top du moment, puis une rangée par catégorie parmi les plus regardées.
- **Catégories** : les jeux et catégories les plus regardés ; une catégorie montre ses lives,
  les plus regardés puis ceux à découvrir.
- **Langue** (sur Lives populaires et dans une catégorie) : toutes, français, anglais, espagnol,
  allemand, italien, portugais ou japonais. Le choix est gardé sur la box.
- **Rechercher** : une barre de recherche en haut à droite de chaque page (flèche du haut),
  et une grande barre sur la page Rechercher. OK ouvre le clavier de Matte ; on cherche une
  chaîne par son nom ou son adresse twitch.tv, ou une catégorie. Les chaînes en direct viennent
  d'abord, sauf si on a écrit le nom exact d'une catégorie.
- **La page d'une chaîne** : Regarder le live, Suivre, Qualité, ses vidéos récentes à revoir et
  ses clips les plus vus du mois. Hors direct, elle annonce le prochain live si la chaîne a
  rempli son programme.

Un live dit depuis combien de temps il dure.

L'appli est en français quand la box l'est, en anglais sinon, et suit un changement de langue sans
être relancée. Les titres et les descriptions des chaînes restent comme elles les ont écrits.

Une page laissée à l'écran se met à jour toutes les deux minutes, et au retour du lecteur ; la
sélection reste sur la même carte. Si Twitch ne répond pas, la page garde ce qu'elle montrait,
ou propose de réessayer. Pendant qu'un live ou une vidéo se lance, Retour annule.

Les lives et les vidéos passent par le lecteur de Matte (HLS, H.264), avec son écran,
ses commandes et son panneau Infos.

**Qualité** (sur la page d'une chaîne) : une liste, Auto, Source, 1080p, 720p, 480p, 360p ou
160p ; le choix est gardé sur la box pour tous les lives et les vidéos. En Auto, l'appli donne au lecteur toutes les
qualités d'un live ou d'une vidéo ; sinon, directement la playlist de cette qualité : la
meilleure de la chaîne pour Source, la meilleure qui ne dépasse pas cette hauteur pour les
autres (ou la plus petite qu'a la chaîne). La source d'un live en 1080p60 demande environ
8,4 Mb/s, 720p environ 4 Mb/s, 480p environ 1,5 Mb/s et 160p moins de 0,3 Mb/s.

Une vidéo réservée aux abonnés de la chaîne, ou que Twitch ne montre pas dans le pays de la
box, le dit au lieu de laisser le lecteur échouer.

Un clip est un fichier d'une seule qualité, qui ne s'adapte pas au débit : en Auto, l'appli
prend le 720p.

Une vidéo à revoir reprend là où on l'avait laissée (sauf près de son début ou de sa fin) ;
l'appli garde la position des 200 dernières vidéos regardées. Ses chapitres (un par jeu ou
catégorie) sont sur la barre du lecteur, et une petite image montre l'endroit visé quand on
avance ou recule. Quand Twitch tarde à les donner, la vidéo part sans eux.

> [!NOTE]
> Ce qui suit dépend de Matte. Les changements de deux branches de PLinV/Matte ne sont
> pas encore dans Matte ; ils sont proposés dans
> [RichardDorian/Matte#197](https://github.com/RichardDorian/Matte/pull/197) (le lecteur) et
> [RichardDorian/Matte#196](https://github.com/RichardDorian/Matte/pull/196) (les polices) :
>
> - [`fix/hls-reload`](https://github.com/PLinV/Matte/tree/fix/hls-reload), le lecteur :
>   un live ne saccade plus quand le réseau suit (la playlist est relue au rythme de ses
>   segments de 2 s, avec 10 s d'avance), reprend après une pub (voir plus bas), et une chaîne
>   en MP4 fragmenté (une partie des lives Twitch) s'ouvre au lieu de charger sans fin ; en Auto, un live
>   comme une vidéo à revoir baisse de qualité par lui-même quand le débit manque. Une
>   vidéo à revoir a sa durée, sa barre de progression, on y avance ou recule où on veut,
>   un passage dont Twitch coupe le son pendant la lecture n'est plus sauté, et la durée
>   d'une vidéo d'un live en cours grandit avec lui.
> - [`fix/polices-apps`](https://github.com/PLinV/Matte/tree/fix/polices-apps) : les
>   titres et les noms en japonais, coréen ou chinois s'affichent.
>
> Sans elles, le lecteur prend toujours la meilleure qualité, un live en Auto peut
> saccader (720p ou 480p le soulage), une vidéo se lit comme un direct, depuis son début,
> sans saut plus loin que ce qui est chargé ni reprise, et ces écritures restent vides.

### Télécommande

| Touche | Ce qu'elle fait |
|---|---|
| Flèches | Se déplacer dans une rangée, passer d'une rangée à l'autre |
| OK | Ouvrir une chaîne, une catégorie ; appuyer sur un bouton |
| Lecture | Sur un live, ou les boutons de sa chaîne : le regarder tout de suite |
| Retour | Page précédente ; annule un lancement ; sur l'accueil, quitte l'appli |

Un lien `twitch:<chaîne>` ou `twitch://channel/<chaîne>` ouvre directement la page de la chaîne,
et `twitch:video/<numéro>` lance une vidéo. L'appli ouvre aussi les adresses twitch.tv d'une chaîne
ou d'une vidéo que lui envoie une autre appli.

## Comment elle parle à Twitch

Sans compte : l'appli lit ce que twitch.tv montre à tout le monde, par l'API GraphQL du
lecteur web de Twitch (`gql.twitch.tv`), puis demande le jeton de lecture d'un live ou d'une
vidéo et donne au lecteur la playlist HLS de `usher.ttvnw.net`. C'est ce que font
streamlink et les autres lecteurs tiers. Ce n'est pas l'API officielle (Helix) : Twitch peut
la changer sans prévenir. Le jeton est public et ne dure que quelques minutes. Twitch ne
l'accepte que dans l'adresse, donc il apparaît dans le panneau Infos du lecteur.

Ce que l'appli encaisse sans mise à jour :

- **Twitch change l'identifiant (Client-ID) de son lecteur web** : s'il refuse celui de
  l'appli, elle relit celui que donne la page de twitch.tv et continue avec.
- **Un refus passager** (réseau coupé, Twitch surchargé) : la demande est refaite une fois.
- **Twitch refuse le jeton de lecture pour un type de lecteur** : l'appli le demande pour le
  suivant (intégré, site, fenêtre détachée).

**Les pubs.** Twitch insère ses pubs dans la playlist d'un live, avec leur propre format
d'image et leurs propres temps, que le lecteur de Matte ne peut pas enchaîner avec le live.
Il les laisse donc de côté : l'image s'arrête le temps de la pub, moins ce qui était déjà
chargé d'avance, puis le live reprend. L'appli demande le jeton du lecteur intégré, que
Twitch laisse en général entrer sans pub ; avec celui de la page twitch.tv, environ un live
populaire sur deux commence par une pub. Essayé dans la VM de Matte avec ce dernier : la pub
est sautée, puis le live s'affiche à 30 images/s.

## Limites connues

**Ce qui dépend de Matte**

- Sans les deux branches de PLinV/Matte citées plus haut (en attente dans les pull requests
  #196 et #197 de Matte), l'appli marche mal : un live en
  Auto peut saccader, les lives en MP4 fragmenté (une partie de ceux de Twitch, de plus en
  plus) chargent sans fin, une vidéo à revoir se lit comme un direct, et les noms en
  japonais, coréen ou chinois restent vides.
- Le lecteur de Matte lit un flux d'un seul tenant : il ne peut pas passer d'un format
  d'image à un autre en cours de lecture. D'où les deux limites suivantes.
- **Pendant une pub, l'image reste figée** le temps de la pub (moins ce qui était chargé
  d'avance), le son coupé, puis le live reprend. La pub n'est pas montrée. Seules des pubs
  au début d'un live ont été vues en vrai ; celles qui arrivent au milieu passent par le
  même chemin, sans avoir été observées.
- **En Auto, un live en MP4 fragmenté garde la qualité choisie au départ** : Twitch donne à
  chaque qualité de ces chaînes sa propre section d'initialisation, que le lecteur ne peut
  pas prendre en route. Si le débit baisse ensuite, ça saccade : choisir 720p ou 480p.
  Les lives en MPEG-TS, eux, changent de qualité en cours de lecture.
- **Au départ, il faut d'abord charger un morceau entier** (10 s de film pour une vidéo à
  revoir) : l'écran reste noir pendant ce temps. Avec 0,5 Mo/s, une vidéo en 1080p60 reprise en
  cours de route a mis entre 20 et 26 s à s'afficher ; une qualité plus basse a moins à charger.
- Un live est joint 10 s avant son direct : il a plus de retard que sur twitch.tv.
- Pas de chat : le lecteur de Matte prend tout l'écran, une appli ne peut rien montrer à côté.
- Pas d'alerte quand une chaîne suivie passe en direct : l'appli ne tourne pas une fois fermée.
- Les emojis des titres sont enlevés : les polices de Matte n'en ont pas.
- **Cette version demande un Matte plus récent que la 0.3.1-beta.1** : celui où les applis
  s'ouvrent par des "intents" (sur sa branche principale depuis le 25 décembre 2026). Un Matte
  plus ancien refuse de l'installer.

**Ce qui dépend de Twitch**

- L'appli passe par l'API du lecteur web de Twitch, pas par l'API officielle. Elle ne
  tient pas sans mise à jour si Twitch change les champs de cette API, ou s'il exige une
  vérification d'intégrité (Client-Integrity) sans compte.
- Sans compte Twitch : pas de connexion, les chaînes suivies ne sont gardées que sur la box et
  celles d'un compte Twitch ne peuvent pas être importées. Les vidéos réservées aux abonnés et celles bloquées dans le pays de la
  box ne se lisent pas (l'appli le dit).
- Les listes ont une fin (24 lives populaires, 48 par catégorie, 40 vidéos par chaîne) : Twitch
  refuse d'en donner la suite sans vérification d'intégrité.
- Certaines vidéos n'ont pas de chapitres ou d'images d'aperçu : Twitch ne les donne pas pour
  toutes.
- Le jeton de lecture apparaît dans l'adresse montrée par le panneau Infos du lecteur. Il
  est public et ne dure que quelques minutes.

**Ce qui n'a pas été essayé**

- Une vraie box (TV, télécommande, décodage matériel autre que celui de la VM).
- Une longue séance de plusieurs heures sur le même live.
- Une box aarch64 : le paquet se construit, il n'a jamais tourné.

## L'appli dans Matte

C'est une appli en bac à sable (décisions 0035 à 0040 de Matte), comme
[Jellyfin](https://github.com/DimMarr/matte-jellyfin) : un conteneur à elle, avec seulement
le réseau (`"permissions": ["network"]`), son dossier `/data`, où elle garde les chaînes
suivies, la qualité, la langue et les positions des vidéos, et son dossier `/cache` pour les
images d'aperçu et celles de l'accueil de Matte. Son interface est en Slint, dessinée avec le système de design de
Matte par le rendu logiciel dans les tampons du shell (`src/platform.rs`, repris de
Jellyfin).

## La compiler

```sh
cargo test
cargo test -- --ignored --nocapture   # contre le vrai Twitch : chaque requête, les jetons, les qualités
MATTE_LANGUAGE=fr cargo run -- --headless --page home --shot shots/home.png   # captures, sans box
```

`--page` peut valoir `home`, `home-empty`, `home-failed`, `live`, `games`, `game`, `search`,
`search-empty`, `channel`, `channel-offline`, `channel-long` (un titre et une description très
longs), `channel-missing`, `resume`, `failed` ou `starting` ; `--keys down,right` appuie d'abord sur ces
touches. Sans `MATTE_LANGUAGE=fr`, les captures sont en anglais : celles de `docs/screenshots/en`
servent au README en anglais, et quatre d'entre elles à l'App Store.

Chaque texte est écrit dans les deux langues là où il sert, `tr("Search", "Rechercher")` en Rust
(`src/lang.rs`) et `Lang.tr(...)` dans `ui/main.slint` : il n'y a pas de fichier de traduction à part.

Pour la box, liée statiquement (voir `docs/apps/oci-publishing.md` dans Matte) :

```sh
tools/payload.sh x86_64   # ou aarch64 : payload-<arch>.tar.zst et manifest-<arch>.json
```

La CI (`.github/workflows/ci.yml`) vérifie le format, Clippy et les tests, fait les captures,
construit ce paquet pour les deux architectures, puis répète une publication complète : envoi,
signature et contrôle par l'outil de Matte, sur un registre et avec une clé qui disparaissent
avec elle.

## La publier

Pour chaque version : la même dans `Cargo.toml`, `manifest.json` et `CHANGELOG.md`, et une
étiquette :

```sh
git tag v0.1.0
git push origin v0.1.0
```

`.github/workflows/release.yml` construit alors les deux paquets, les pousse signés sur
`ghcr.io/plinv/matte-twitch` et crée la release GitHub. Il s'arrête avant de publier si la clé
n'est pas celle de `matte-repo.toml`, que les box refuseraient.

La clé de signature a été créée une fois avec [cosign](https://github.com/sigstore/cosign)
(`cosign generate-key-pair`). Sa partie publique est dans `keys`, dans `matte-repo.toml` ;
`cosign.key` et son mot de passe sont dans les secrets `COSIGN_PRIVATE_KEY` et `COSIGN_PASSWORD`
du dépôt, et ne vont jamais dans git. Pour en changer : ajouter la nouvelle à `keys`, remplacer les
secrets, puis marquer l'ancienne `revoked = true` si elle a fuité.

## Licence

GPL-3.0-or-later, comme Matte. Twitch est une marque de Twitch Interactive, Inc. ;
cette appli n'est ni faite ni soutenue par Twitch.
