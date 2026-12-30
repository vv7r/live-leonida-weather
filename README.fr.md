# Live Leonida Weather

![Live Leonida Weather : la météo réelle dans GTA VI](docs/cover.png)

*English: [README.md](README.md)*

La météo réelle dans GTA VI. Le mod demande à [Open-Meteo](https://open-meteo.com/) le temps
qu'il fait dans une vraie ville, Miami par défaut, et le jeu affiche le même : soleil,
nuages, brouillard, pluie ou orage, avec un passage en douceur de l'un à l'autre.

C'est un plugin pour **VISE (VI Script Extender)**, écrit en Rust, avec une page de réglages
dans le menu **Kerosene** quand Kerosene est installé. Il est fait pour le mode histoire hors
ligne uniquement.

> **État : 0.1.0, une première version.** Le mod a été fait et joué sur une seule
> configuration : la version Xbox Series 1.0.2.1 de GTA VI sous Vodka Continued, avec
> ViceHook 0.33.0 comme hôte VISE et Kerosene 0.15.0. Là, la météo suit la ville, la pluie
> arrive et repart, et la page du menu fonctionne. Il n'a pas encore tourné sous VISE
> lui-même ni sous un autre portage : la section
> [Ce qui n'est pas encore vérifié](#ce-qui-nest-pas-encore-vérifié) dit ce qui reste ouvert.
> Si vous l'essayez ailleurs, dites-nous comment ça se passe.

**En jeu, deux fois le même endroit**

| Soleil dans la vraie ville | Orage dans la vraie ville |
|---|---|
| ![Le jeu sous un ciel dégagé](docs/sunny.jpg) | ![Le même endroit sous l'orage](docs/thunderstorm.jpg) |

## Ce qu'il fait

- Il récupère la météo toutes les 15 minutes, sur un fil d'exécution à lui. Le jeu n'attend
  jamais le réseau.
- Il ne change la météo du jeu que lorsque la vraie a changé, en 45 secondes. La météo reste
  ensuite en place jusqu'au changement suivant : le cycle météo du jeu attend.
- Il suit la vitesse réelle du vent.
- Il laisse la météo au jeu pendant une mission de l'histoire et la remet à la fin.
- Il affiche un court message quand la météo change.
- En option, il règle l'horloge du jeu sur l'heure locale de la ville.
- Avec Kerosene, tous les réglages sont dans le menu et s'appliquent aussitôt, sans
  rechargement.
- Hors ligne, ou quand Open-Meteo ne répond pas, il ne se passe rien : la dernière météo
  reste et une ligne est écrite dans le journal.

## Installation

1. Il faut un hôte VISE qui charge les plugins `.asi`. Le mod a été fait avec ViceHook
   0.33.0, qui fait tourner les plugins VISE (à partir de 0.13.0). Il parle l'interface de
   plugin de VISE, donc VISE lui-même devrait le charger aussi, mais cela n'a pas été essayé.
2. Pour la page de réglages dans le jeu : [Kerosene](https://github.com/ACDevkit/Kerosene)
   0.10.0 ou plus récent. Sans lui, le mod fonctionne pareil et se règle dans son fichier.
3. Téléchargez `LiveLeonidaWeather-0.1.0.zip` depuis la
   [dernière release](https://github.com/vv7r/live-leonida-weather/releases/latest), décompressez-le et copiez
   `LiveLeonidaWeather.asi` dans le dossier des mods, à côté des fichiers de l'hôte (et à
   côté de `Kerosene.asi`, pour la page).
4. Lancez le jeu. À son premier chargement, le mod écrit deux fichiers à côté du `.asi` :
   `live_leonida_weather.toml` (les réglages) et `live_leonida_weather.log` (le journal).

Pour être sûr que le fichier vient bien de l'auteur, voyez
[Vérifier ce que vous téléchargez](#vérifier-ce-que-vous-téléchargez).

**Pour mettre à jour**, remplacez le `.asi`. Votre fichier de réglages est conservé.

**Pour le retirer**, coupez d'abord **Activé** dans le menu (ou mettez `enabled = false` et
rechargez), pour que le jeu retrouve sa propre météo, puis supprimez les trois fichiers.

## Réglages

Il y a deux façons de les changer, et les deux finissent dans le même fichier.

### Dans le menu Kerosene

Avec [Kerosene](https://github.com/ACDevkit/Kerosene) 0.10.0 ou plus récent dans le même
dossier, ouvrez son menu (F4) et allez dans **Addons > Live Leonida Weather** :

| Ligne | |
|---|---|
| Météo, État | Le dernier relevé pour la ville, et ce que fait le mod en ce moment |
| Activé | L'interrupteur général du mod |
| Ville | Tapez le nom d'une ville : elle est recherchée, puis suivie |
| Mise à jour toutes les, Durée du changement | La fréquence de récupération de la météo, et le temps que prend un changement |
| Vent, Horloge | Suivre la vitesse réelle du vent ; régler l'horloge sur l'heure de la ville. Les deux portent la marque EXP : pas encore vérifiés en jeu |
| Pause pendant les missions, Notifications | Comme leur nom l'indique |
| Mettre à jour maintenant, Réappliquer | Récupérer la météo tout de suite ; remettre la météo dans le jeu |
| Types de météo | Une page avec le type de météo du jeu pour chaque sorte de météo |

Un changement s'applique aussitôt et est écrit dans `live_leonida_weather.toml` une seconde
plus tard. Le fichier est alors réécrit en entier à partir des réglages, donc les
commentaires que vous y auriez ajoutés sont perdus. **Turn Everything Off** de Kerosene
coupe le mod, et désactiver l'addon dans les *Addon Settings* de Kerosene le met en veille
jusqu'à ce qu'il soit réactivé.

Les coordonnées ne se donnent que dans le fichier : une ville tapée dans le menu est
toujours recherchée par son nom.

La page et les messages du mod sont en anglais ou en français. Ils suivent la langue du
menu Kerosene ; `language` dans le fichier (`"en"`, `"fr"`) en impose une. Kerosene ne
traduit le texte d'un addon que s'il est, mot pour mot, l'un des siens : le mod apporte donc
ses propres traductions. Avec une autre langue, la page est en anglais. Un changement de
langue se voit après un rechargement des plugins.

### Dans le fichier

Modifiez `live_leonida_weather.toml`, puis rechargez les plugins ou relancez le jeu.

| Clé | Défaut | Ce qu'elle fait |
|---|---|---|
| `enabled` | `true` | `false` : le plugin se charge mais ne fait rien et ne demande rien, jusqu'à ce qu'il soit activé dans le menu ou le fichier |
| `city` | `"Miami"` | Le nom de la ville, affiché dans les messages. Recherchée par son nom quand les deux coordonnées sont retirées |
| `latitude`, `longitude` | `25.7617`, `-80.1918` | Utilisées telles quelles quand les deux sont dans le fichier |
| `poll_interval_minutes` | `15` | La fréquence de récupération de la météo. 5 au minimum |
| `transition_seconds` | `45` | Le temps que prend un changement de météo. 0 : changement immédiat |
| `sync_wind` | `true` | Suivre la vitesse réelle du vent |
| `sync_time` | `false` | Régler l'horloge du jeu sur l'heure locale de la ville, une fois par seconde. Dormir dans le jeu ne fait alors plus passer le temps : l'horloge est remise dès le réveil |
| `pause_during_missions` | `true` | Laisser la météo au jeu pendant une mission de l'histoire |
| `show_notifications` | `true` | Un court message quand la météo change |
| `language` | `"auto"` | La langue de la page du menu et des messages : `"auto"` (celle de Kerosene, quand le mod l'a), `"en"` ou `"fr"` |

**Pour suivre une autre ville**, changez `city` et supprimez les lignes `latitude` et
`longitude` :

```toml
city = "Key West"
```

Le mod demande alors les coordonnées de la ville à l'API de géocodage d'Open-Meteo. Une
ville inconnue ramène à Miami, avec une ligne dans le journal.

Un fichier qui contient une erreur n'est pas écrasé : le mod utilise les valeurs par défaut
et le journal dit ce qui ne va pas. Une valeur hors limites est corrigée, et le journal le
signale.

#### Types de météo

Open-Meteo donne un code météo WMO. Le mod en fait l'une de neuf sortes de météo, et chaque
sorte correspond à un type de météo du jeu :

| Code WMO | Sorte | Type de météo du jeu |
|---|---|---|
| 0 | Ensoleillé | `am_sunny` |
| 1 | Dégagé | `am_clear` |
| 2 | Partiellement nuageux | `am_scattered_clouds` |
| 3 | Couvert | `am_overcast` |
| 45, 48 | Brouillard | `am_fog` |
| 51 à 57 | Bruine | `am_drizzle` |
| 61 à 63, 66 | Pluie | `am_rain` |
| 65, 67, 80 à 82 | Forte pluie | `am_heavyrain` |
| 95 à 99 | Orage | `am_thunder_storm` |
| 71 à 77, 85, 86 (neige) | Couvert | `am_overcast` |
| tout autre code | Dégagé | `am_clear` |

Si le jeu n'en affiche pas un, donnez à cette sorte un autre type de météo dans la section
`[weather_names]` du fichier de réglages :

```toml
[weather_names]
rain = "am_shower"
```

## Vérifier ce que vous téléchargez

Un plugin s'exécute à l'intérieur de votre jeu : une minute pour vérifier d'où il vient
n'est pas de trop.

- **Le code.** Chaque commit et chaque étiquette de version de ce dépôt est signé avec la
  clé de l'auteur. GitHub les marque **Verified**, et la branche principale refuse tout
  commit non signé : personne ne peut en glisser un sous le nom de l'auteur.
- **Le zip.** `SHA256SUMS.txt`, à côté du zip sur la page de la release, contient son
  empreinte SHA-256. Comparez-la avec celle que calcule votre PC :

  ```
  certutil -hashfile LiveLeonidaWeather-0.1.0.zip SHA256
  ```

- **La signature.** `SHA256SUMS.txt.sig` est ce fichier signé avec la même clé, dont la
  partie publique est le fichier [`allowed_signers`](allowed_signers) de ce dépôt. Avec les
  trois fichiers dans un même dossier, dans une invite de commandes (`cmd`, pas PowerShell) :

  ```
  ssh-keygen -Y verify -f allowed_signers -I 68351371+vv7r@users.noreply.github.com -n file -s SHA256SUMS.txt.sig < SHA256SUMS.txt
  ```

  La réponse est `Good "file" signature`. `ssh-keygen` est fourni avec Windows 10 et plus
  récent.

Ne téléchargez le mod que depuis la page des releases de ce dépôt.

## Ce qu'il envoie sur le réseau

Uniquement ce qu'il faut pour demander la météo, en HTTPS, à Open-Meteo :

- `https://api.open-meteo.com/v1/forecast` avec la latitude et la longitude du fichier de
  réglages ;
- `https://geocoding-api.open-meteo.com/v1/search` avec le nom de la ville, seulement quand
  le fichier n'a pas de coordonnées.

Rien sur vous, votre PC ou votre jeu n'est envoyé. Comme pour toute requête web, Open-Meteo
voit l'adresse IP d'où elle vient. Aucune clé d'API n'est nécessaire. Tant que le mod est
coupé, aucune requête n'est faite, et la météo n'est jamais demandée plus d'une fois en dix
secondes (la recherche d'une ville et sa météo comptent pour une).

## Compilation

Il faut Rust 1.77 ou plus récent avec la cible `x86_64-pc-windows-msvc`, et les outils de
compilation MSVC avec lesquels il édite les liens.

```
build.cmd
```

lance les tests, compile la DLL en mode release et la copie dans
`dist\LiveLeonidaWeather.asi`. Il garde aussi les chemins de votre PC hors du fichier (le
compilateur y écrirait votre dossier utilisateur). `package.ps1` fabrique ensuite le zip de
la release et son `SHA256SUMS.txt`. À la main :

```
cargo test
cargo build --release
copy target\release\live_leonida_weather.dll dist\LiveLeonidaWeather.asi
```

Le runtime C est lié statiquement (`.cargo/config.toml`), donc le `.asi` n'a pas besoin du
redistribuable Visual C++.

Sous Linux, `cargo build --release` donne `liblive_leonida_weather.so`. Rien dans le code
n'est lié à Windows, sauf la recherche du dossier du plugin : là, les réglages et le journal
vont à côté de l'exécutable du jeu. Il n'a pas tourné sous un hôte VISE Linux.

## Tests

`cargo test` n'a besoin ni du jeu ni du réseau. Il couvre le JSON d'Open-Meteo, chaque
groupe de codes WMO, le fichier de réglages (écrit, relu, corrigé, cassé, réenregistré), le
fil d'arrière-plan (mis en pause, relancé, envoyé vers une autre ville), la pause pendant
les missions avec un faux pont vers le jeu, la disposition de chaque structure des
interfaces comparée aux en-têtes C, un chargement complet suivi de ticks et d'un
déchargement contre une table d'hôte faite pour le test, et la page du menu utilisée ligne
par ligne contre un Kerosene fait pour le test.

`test\run_host_sim.cmd` va un cran plus loin : il compile en C un petit hôte VISE et un
petit Kerosene contre les vrais `vise.h` et `kerosene_addon.h`, y charge le `.asi` compilé,
affiche chaque native que le plugin appelle, et utilise la page du menu comme le ferait un
joueur. Il lui faut `gcc` et le réseau, car le plugin interroge alors Open-Meteo pour de
vrai. Les deux en-têtes sont dans `third_party/`.

## Comment il est fait

| Fichier | Ce qu'il contient |
|---|---|
| `src/lib.rs` | `vise_plugin_init`, `vise_plugin_shutdown`, le tick, le fichier journal |
| `src/vise_abi.rs` | L'interface C de VISE (`vise.h`, ABI 1.8) en Rust, et une copie vérifiée de la table de l'hôte |
| `src/bridge.rs` | Le trait `GameBridge` : tous les appels vers le jeu. `ViseBridge` est le vrai, `MockGameBridge` celui des tests |
| `src/kerosene.rs` | La page dans le menu Kerosene : l'interface d'addon de Kerosene (`kerosene_addon.h`) en Rust, et les lignes |
| `src/i18n.rs` | Les textes de la page et des messages, en anglais et en français, et la façon dont la langue est trouvée |
| `src/config.rs` | Le fichier de réglages |
| `src/weather_api.rs` | Le client Open-Meteo et son fil d'arrière-plan |
| `src/mapper.rs` | Des codes WMO vers la météo, le vent, le hachage des noms de météo |
| `src/sync.rs` | Quand changer quoi : cadence, changements, pause pendant les missions |

Trois règles valent partout :

- **Pas de réseau sur les fils du jeu.** Le tick ne fait que lire le dernier relevé dans un
  `Arc<Mutex<Option<WeatherSnapshot>>>` partagé.
- **Rien ne fait tomber le jeu.** Aucun `unwrap` hors des tests, chaque fonction appelée par
  l'hôte rattrape les paniques, et chaque échec finit en ligne dans le journal.
- **Rien n'est deviné sur le jeu.** Les deux interfaces sont transcrites des en-têtes de
  VISE et de Kerosene. Les natives sont demandées par leur nom à l'hôte
  (`resolve_native_name`), jamais par un identifiant écrit en dur, et un nom que l'hôte ne
  connaît pas coupe seulement la fonction concernée.

## Ce qui n'est pas encore vérifié

Les appels météo ont été essayés en jeu le 30 décembre 2026 (ViceHook 0.33.0, Kerosene
0.15.0, version 1.0.2.1 du jeu) : le changement sur une durée, les neuf noms de types de
météo et le fait de rendre la météo au jeu fonctionnent tous comme le mod les utilise, et
on a vu le mod suivre une ville sous l'orage, puis une ville ensoleillée. Une chose trouvée
à cette occasion : le jeu ignore un changement de 0 seconde, donc « immédiat » vaut 0,2 s.
Ce qui n'est pas encore vérifié :

- **La page du menu** se charge dans Kerosene 0.15.0 et y a été utilisée par un joueur. Ses
  lignes n'ont pas été vérifiées une par une.
- **La langue** est lue dans la ligne `language` de `Kerosene\settings.ini`, ce que le guide
  des addons de Kerosene ne garantit pas. Si un Kerosene plus récent la range ailleurs, la
  page est en anglais tant que `language` n'est pas défini dans le fichier du mod.
- **La vitesse du vent.** Le jeu prend la valeur et la restitue, mais ce qu'elle change à
  l'écran, et le fait que son unité soit le mètre par seconde, n'ont pas été vérifiés. Elle
  est plafonnée à 12. `sync_wind = false` la laisse de côté.
- **La direction du vent n'est pas appliquée.** Aucune native n'est connue pour cela. Celle
  d'abord listée comme `SET_WIND_DIRECTION` règle en réalité l'humidité du sol, donc le mod
  ne l'appelle pas.
- **Les missions.** La pause écoute les événements `mission_started` et `mission_ended` de
  l'hôte, que ViceHook émet sur la version 1.0.2.1 du jeu. Sur un hôte qui ne les a pas, la
  météo n'est jamais mise en pause, et une mission déjà en cours au chargement du mod n'est
  pas vue. Tant que le mod écoute, ViceHook cherche les missions toutes les quelques
  secondes, ce qui peut se sentir comme un bref à-coup : `pause_during_missions = false`
  l'évite.
- **Le déchargement.** Coupé (la ligne Activé, Turn Everything Off, l'addon désactivé dans
  Kerosene), le mod rend la météo au cycle du jeu, ce qui prend environ une minute. Retiré
  ou rechargé alors qu'il est actif, il ne le peut pas : la météo qu'il a posée reste, car
  le cycle du jeu attend derrière une météo posée par un script. Coupez-le avant de le
  retirer.
- **Les notifications** sont dessinées avec la surcouche de l'hôte (ABI 1.4). Sur un hôte
  qui ne l'a pas, elles vont dans le journal de l'hôte.

## Crédits

- Données météo par [Open-Meteo](https://open-meteo.com/), sous licence
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Leur API gratuite est réservée
  à un usage non commercial.
- L'interface de plugin est le `vise.h` de VISE, MIT, Copyright (c) 2026 letilav0.
- La page du menu parle l'interface d'addon de Kerosene, `kerosene_addon.h`, MIT, Copyright
  (c) 2026 ACDevkit and the Kerosene contributors.
- Les noms des natives et leur usage viennent du SDK et de la documentation de
  [ViceHook](https://github.com/0x000NULL/vicehook) ; les noms des types de météo aussi de
  la page météo de [Kerosene](https://github.com/ACDevkit/Kerosene).

`THIRD_PARTY.md` (en anglais) contient les mentions complètes, avec les bibliothèques Rust
compilées dans le `.asi`.

## Licence

MIT. Voir `LICENSE`.

Ce mod n'est pas réalisé par Rockstar Games ni Take-Two Interactive, et n'a aucun lien avec
eux.
