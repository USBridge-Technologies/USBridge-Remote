# USBridge Remote

<div align="center">
  <img src="./assets/banner6.svg" width="1400" alt="USBridge Remote: bureau à distance à faible latence et KVM-over-IP">
</div>

<div align="center">

[English](README.md) | [Deutsch](docs/README_DE.md) | [Français](docs/README_FR.md) | [Italiano](docs/README_IT.md) | [Español](docs/README_ES.md) | [Português (Brasil)](docs/README_PT_BR.md) | [Українська](docs/README_UA.md) | [Polski](docs/README_PL.md) | [日本語](docs/README_JA.md) | [한국어](docs/README_KO.md) | [简体中文](docs/README_ZH.md)

[![Windows](https://img.shields.io/badge/Windows-0078D6?logo=windows&logoColor=white)](#)
[![macOS](https://img.shields.io/badge/macOS-000000?logo=apple&logoColor=white)](#)
[![Linux](https://img.shields.io/badge/Linux-FCC624?logo=linux&logoColor=black)](#)
[![Android](https://img.shields.io/badge/Android-3DDC84?logo=android&logoColor=white)](https://play.google.com/store/apps/details?id=io.usbridge.client)
[![iOS](https://img.shields.io/badge/iOS-000000?logo=apple&logoColor=white)](https://apps.apple.com/us/app/usbridge-remote-desktop/id6787665935)
[![Discord](https://img.shields.io/badge/Discord-Join-5865F2?logo=discord&logoColor=white)](https://discord.com/invite/xqQ6ybkfWS)

</div>

---

**USBridge Remote** est un écosystème de **bureau à distance** à faible latence et de **KVM-over-IP** : un client pour Windows, macOS, Linux, Android, iOS et le navigateur, un agent hôte avec un streamer de jeux **Sunshine / Moonlight** intégré, et un firmware IP-KVM pour les cartes **Radxa Zero 3W/3E**, **Radxa Cubie A7Z** et **Sipeed NanoKVM**. Il combine l'**accès BIOS au niveau matériel** et le **bureau à distance logiciel** dans une seule interface, avec un passthrough USB pour les manettes de jeu, les tablettes Wacom, les MIDI et les microphones, et un réseau P2P Tailscale sans redirection de port.

<div align="center">
  <img src="./assets/Functions.svg" width="1400" alt="Fonctionnalités de USBridge Remote : bureau à distance, streaming de jeux, passthrough USB, KVM matériel">
</div>


## Télécharger

**Installateur tout-en-un (Client + Agent, choisissez l'un ou les deux lors de la configuration) :** [Windows x86_64 Setup (.exe)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-Windows-x86_64-Setup.exe) · [Windows ARM64 Setup (.exe)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-Windows-arm64-Setup.exe) · [Image disque macOS (.dmg)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-macOS-arm64.dmg)

Sur Windows, le pilote d'affichage virtuel de l'Agent (streaming sans moniteur attaché) est sa propre case à cocher : cochée par défaut, décochée dans une machine virtuelle sans GPU réel, où l'écran de la VM est streamé. Détails dans la [documentation de l'Agent](agent/docs/README.md#platform-notes-from-the-top-level-readme).

Tous les fichiers sont sur la [dernière version](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest).

### Client
Le Client est l'interface de contrôle — installé sur votre station de travail ou votre ordinateur portable (ou exécuté directement dans votre navigateur). Il gère les connexions, le bureau à distance en direct, le passthrough de périphériques virtuels et le registre des instantanés.

| Plateforme | Installateur | Portable | Packages / Store |
| :--- | :--- | :--- | :--- |
| **Windows** x86_64 | [Setup (.exe)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-Windows-x86_64-Setup.exe) | [Portable (.zip)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Windows-x86_64.zip) | — |
| **Windows** ARM64 (Snapdragon) | [Setup (.exe)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-Windows-arm64-Setup.exe) | [Portable (.zip)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Windows-arm64.zip) | — |
| **macOS** Apple Silicon | [Image disque (.dmg)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-macOS-arm64.dmg) | — | — |
| **Linux** x86_64 | [Debian / Ubuntu (.deb)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Linux-x86_64.deb) · [Fedora / RHEL (.rpm)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Linux-x86_64.rpm) · [Arch (.pkg.tar.zst)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Linux-x86_64.pkg.tar.zst) | [AppImage](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Linux-x86_64.AppImage) | [APT · DNF · pacman · Flatpak repository](#install-from-the-terminal) · [Snap Store](https://snapcraft.io/usbridge-client) |
| **Android** ARM64 | [APK (auto-mise à jour)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Android-arm64-selfupdate.apk) | — | [Google Play](https://play.google.com/store/apps/details?id=io.usbridge.client) |
| **iOS / iPadOS** | — | — | [App Store](https://apps.apple.com/us/app/usbridge-client/id6787665935) |
| **Navigateur Web** | — | [Ouvrir web.usbridge.io](https://web.usbridge.io) | — |

### Installer depuis le terminal

Une commande installe le Client et l'Agent. Sur Linux, il choisit le package natif pour votre distribution (apt sur Debian/Ubuntu, dnf sur Fedora/RHEL, pacman sur Arch), et le package ajoute le dépôt signé USBridge, donc les applications se mettent à jour avec le reste du système :

```sh
# Linux et macOS
curl -fsSL https://www.usbridge.io/install.sh | sh
# Agent uniquement (une machine que vous atteignez uniquement à distance)
curl -fsSL https://www.usbridge.io/install.sh | sh -s -- --agent
```

```powershell
# Windows (PowerShell)
irm https://www.usbridge.io/install.ps1 | iex
```

```sh
# Client depuis le Snap Store (Ubuntu, et Arch avec snapd depuis l'AUR)
sudo snap install usbridge-client
# Microphone, MIDI, manettes de jeu, webcam, USB, réglage Wi-Fi, disques externes
for p in audio-record alsa joystick camera raw-usb network-manager network-observe hardware-observe removable-media; do sudo snap connect usbridge-client:$p; done
```

```sh
# Client depuis le dépôt Flatpak signé USBridge, toute distribution
flatpak install --user https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/main/scripts/flatpak/io.usbridge.Client.flatpakref
flatpak run io.usbridge.Client
```

<details>
<summary><b>Ajouter le dépôt Flatpak manuellement</b></summary>

Le dépôt est signé avec la même clé que le dépôt APT, et `flatpak update` apporte de nouvelles versions. Le runtime provient de Flathub.

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak remote-add --user --if-not-exists usbridge https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/main/scripts/flatpak/usbridge.flatpakrepo
flatpak install --user usbridge io.usbridge.Client
```

Passer les périphériques USB de cet ordinateur à la machine distante nécessite des droits root et fonctionne à partir du package `.deb`, `.rpm` ou Arch, pas depuis le Flatpak.
</details>

<details>
<summary><b>Ajouter le dépôt APT manuellement (Debian / Ubuntu)</b></summary>

```sh
curl -fsSL https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/main/scripts/deb/usbridge-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/usbridge-archive-keyring.gpg >/dev/null
echo "deb [arch=amd64 signed-by=/usr/share/keyrings/usbridge-archive-keyring.gpg] https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download ./" \
  | sudo tee /etc/apt/sources.list.d/usbridge.list
sudo apt update && sudo apt install usbridge-client usbridge-agent
```

Un package `.deb`, `.rpm` ou Arch téléchargé configure le même dépôt lors de son installation.
</details>

🌐 **Client Web Zero-Install** : Aucune installation requise. Ouvrez simplement [web.usbridge.io](https://web.usbridge.io) pour vous connecter instantanément. *(Remarque : Le client web fonctionne avec certaines limitations de fonctionnalités et de performances en raison de la sécurité du navigateur et des contraintes WebRTC. Pour une expérience complète et sans compromis, utilisez les applications natives).* Le client web atteint un Agent via son nom Tailscale (`<name>.<tailnet>.ts.net`), pour lequel Tailscale délivre un certificat de confiance pour les navigateurs : connectez-vous à Tailscale dans l'Agent et utilisez un navigateur sur le même tailnet. Consultez la ligne **Statut → Certificat** de l'Agent, ou la [documentation de l'Agent](agent/docs/README.md#platform-notes-from-the-top-level-readme) pour plus de détails. Un KVM USBridge sert également le client web lui-même à `https://<kvm>:9443/`.

## Agent

L'Agent s'exécute sur la machine cible — le serveur ou le PC que vous souhaitez accéder à distance. Il capture l'écran et le son, passe votre clavier, votre souris et votre manette à cette machine, et se connecte via Tailscale.

<table>
  <tr>
    <!-- Left Column: Downloads Table -->
    <td valign="middle">
      <table>
        <tr>
          <th>Plateforme</th>
          <th>Téléchargements</th>
        </tr>
        <tr>
          <td><b>Windows</b><br>x86_64</td>
          <td><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Windows-x86_64-Setup.exe">Setup (.exe)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Windows-x86_64.zip">Portable (.zip)</a></td>
        </tr>
        <tr>
          <td><b>Windows</b><br>ARM64</td>
          <td><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Windows-arm64-Setup.exe">Setup (.exe)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Windows-arm64.zip">Portable (.zip)</a></td>
        </tr>
        <tr>
          <td><b>macOS</b><br>Apple Silicon</td>
          <td><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-macOS-arm64.dmg">Image disque (.dmg)</a></td>
        </tr>
        <tr>
          <td><b>Linux</b><br>x86_64</td>
          <td><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Linux-x86_64.deb">Debian / Ubuntu (.deb)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Linux-x86_64.rpm">Fedora / RHEL (.rpm)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Linux-x86_64.pkg.tar.zst">Arch (.pkg.tar.zst)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Linux-x86_64.AppImage">AppImage (portable)</a></td>
        </tr>
      </table>
    </td>
    <!-- Right Column: Image -->
    <td valign="middle" width="450">
      <img src="./assets/agent-screenshot.svg" alt="Fenêtre de l'Agent USBridge : jeton de connexion, adresse Tailscale et statut du stream" width="100%">
    </td>
  </tr>
</table>

## Fonctionnalités

**Encodage accéléré par matériel :** NVIDIA **NVENC** · AMD **AMF** · Intel **QSV** · Linux **VAAPI** · plus H.264 logiciel **(OpenH264)** pour les VM et les machines sans encodeur GPU

<table>
  <tr>
    <td width="33%" valign="top">
      <code>FONCTIONNALITÉ DE BASE</code><br><br>
      <b>SUNSHINE OPEN-SOURCE</b><br>
      <i>Streaming de jeux standard</i><br><br>
      ✓ Streamer Sunshine open-source intégré<br>
      ✓ <a href="https://www.usbridge.io/sunshine-vs-apollo/">Streamers alternatifs</a> : Vibepollo (fork Sunshine avec Apollo intégré, Windows) et punktfunk (compatible Moonlight, Windows & Linux), changement en un clic<br>
      ✓ Benchmark intégré pour comparer Sunshine, RustShine, Vibepollo et punktfunk sur votre propre matériel et réseau<br>
      ✓ Accès bureau & jeux à faible latence<br>
      ✓ Presse-papiers de fichiers & texte bidirectionnel<br>    
      ✓ Commutation d'affichage multi-moniteurs<br>
      ✓ Réseau P2P Tailscale intégré<br>
      ✓ Accès invité : invitez des personnes par e-mail avec un rôle et une date de fin<br>
      ✓ Support Wayland natif (capture sans invite)
    </td>
    <td width="33%" valign="top">
      <code>+ FONCTIONNALITÉS DE BASE</code><br><br>
      <b>USBRIDGE GRATUIT</b><br>
      <i>Moteur de stream basé sur Rust</i><br><br>
      ✓ Protocole distant personnalisé à connexion instantanée<br>
      ✓ Passthrough de périphérique <a href="https://www.usbridge.io/usb-passthrough/">USB brut</a><br>
      ✓ Streaming adaptatif optimisé pour la stabilité Wi-Fi<br>
      ✓ HDR10<br>
      ✓ Précision des couleurs chroma 4:4:4 sans perte<br>
      ✓ Passthrough de microphone (client → hôte)<br>
      ✓ Passthrough de périphérique MIDI (client → hôte)<br>
      ✓ Encodage GPU : NVENC, AMF, QSV, VAAPI<br>
      ✓ H.264 logiciel (OpenH264) pour les VM sans GPU<br>
      ✓ <a href="https://www.usbridge.io/pyrowave/">PyroWave</a> codec à faible latence (par Valve)<br>
      ✓ Gestion d'affichage virtuel sans tête<br>
      ✓ Passthrough de contrôleur de manette à faible latence<br>
      ✓ Accès client navigateur web (aucune installation requise)<br>
      ✓ Accès pré-login Windows (saisie sécurisée des identifiants)
    </td>
    <td width="33%" valign="top">
      <code>+ FONCTIONNALITÉS DE BASE</code> <code>+ FONCTIONNALITÉS GRATUITES</code><br><br>
      <b>USBRIDGE PRO</b><br>
      <i>Flux de travail professionnels</i><br><br>
      ✓ Support de tablette Wacom avec pression & inclinaison (<a href="https://www.usbridge.io/macos-wacom-support/">macOS aussi</a>)<br>
      ✓ <a href="https://www.usbridge.io/hardware-agent/">Firmware KVM matériel</a> pour Radxa Zero 3W/3E, Radxa Cubie A7Z et Sipeed NanoKVM : accès BIOS/UEFI, médias virtuels ISO, instantanés Btrfs (19 $ à vie par appareil, évaluation gratuite de 24 h)<br>
      ✓ <a href="https://www.usbridge.io/moonlight-hardware-streamer/">Streamer Moonlight matériel</a> sur ces cartes : toute source HDMI (PC, PS5, Xbox, Switch) vers Moonlight à 1080p 60 FPS, sans logiciel sur la source<br><br>
    </td>
  </tr>
</table>

## Démarrage rapide

1. **Installez l'Agent** sur la machine que vous souhaitez accéder à distance. Lancez-le — il affichera un jeton de connexion et une adresse Tailscale. Connectez Tailscale si vous avez besoin d'un accès sur Internet.

2. **Installez le Client** sur votre station de travail, ordinateur portable ou téléphone.

3. **Ajoutez une connexion** — entrez l'adresse IP ou l'adresse Tailscale affichée dans la fenêtre de l'Agent. C'est tout.

<div align="center">
  <img src="./assets/QuickStart.svg" width="1400" alt="Démarrage rapide de USBridge Remote : installer l'agent, installer le client, se connecter">
</div>

## Intégration matérielle

<table>
  <tr>
   <td width="33%" valign="top">
      <b>Contrôle BIOS au niveau matériel</b><br>
      USBridge Remote s'intègre nativement avec l'appareil USBridge-KVM 2.0 pour la gestion hors bande, bare-metal avant le démarrage du système d'exploitation. C'est également le premier streamer Moonlight matériel : le client Moonlight standard se couple avec le KVM et stream toute source HDMI (un PC ou une console de jeu) sans logiciel dessus.<br><br>
      <a href="https://www.usbridge.io/hardware-agent?utm_campaign=readme-kvm&utm_medium=readme&utm_source=github#buy-usbridge-kvm-2-0"><img src="https://img.shields.io/badge/Buy-USBridge--KVM_2.0-2da44e?style=for-the-badge" alt="Acheter USBridge-KVM 2.0"></a>
    </td>
    <td width="33%" valign="top">
      <b>Firmware IP-KVM DIY</b><br>
      Flashez le firmware officiel sur une carte compatible (Radxa Zero 3W/3E, Radxa Cubie A7Z) avec un dongle de capture HDMI vers USB pour construire votre propre IP-KVM. Sur un <b>Sipeed NanoKVM</b>, il remplace le firmware d'origine : vidéo fluide à 60 FPS au lieu d'une image saccadée, audio et microphone, manettes de jeu, passthrough USB et support Moonlight (<a href="https://www.usbridge.io/hardware-agent/">téléchargez le firmware</a>).<br><br>
      <a href="https://www.usbridge.io/hardware-agent"><img src="https://img.shields.io/badge/DOWNLOAD-DIY_FIRMWARE-007ec6?style=for-the-badge" alt="Obtenir le Firmware"></a>
    </td>
    <td width="33%" valign="top">
      <b>Dongle matériel USB/IP (ESP32-S3)</b><br>
      Le passthrough USB logiciel atteint une limite sur macOS : il n'y a pas de pilote VHCI auquel se rattacher, donc une tablette Wacom distante (ou tout autre périphérique USB) ne peut pas être présentée comme un matériel réel. Ce dongle se branche dans le Mac et fait en matériel ce que <code>vhci-hcd</code> fait en logiciel ailleurs — le périphérique exporté s'énumère avec son propre VID/PID, lié par le pilote propre à macOS.<br><br>
      <a href="esp32-acm/README.md"><img src="https://img.shields.io/badge/Open_Hardware-esp32--acm-f59e0b?style=for-the-badge" alt="firmware & docs esp32-acm"></a>
    </td>
  </tr>
</table>

### NanoKVM avec firmware USBridge : 60 FPS au lieu de latence

<div align="center">
  <a href="https://www.youtube.com/watch?v=q8rX7o-Svqs"><img src="https://img.youtube.com/vi/q8rX7o-Svqs/maxresdefault.jpg" width="720" alt="Vidéo : Sipeed NanoKVM flashé avec firmware USBridge stream à 60 FPS avec presque aucune latence d'entrée"></a>
  <br><br>
  <img src="https://img.shields.io/badge/1080p-60_FPS-2da44e?style=flat-square" alt="1080p 60 FPS">
  <img src="https://img.shields.io/badge/Tailscale-P2P-242424?style=flat-square&logo=tailscale&logoColor=white" alt="Tailscale P2P">
  <img src="https://img.shields.io/badge/Audio-son_%2B_mic-007ec6?style=flat-square" alt="Audio : son et microphone">
  <img src="https://img.shields.io/badge/FEC-récupération_de_perte_de_paquet-f59e0b?style=flat-square" alt="FEC : correction d'erreur en avant">
</div>

Une vidéo de 2 minutes : un Sipeed NanoKVM avec une latence importante dans un laboratoire à domicile devient un KVM à 60 FPS sur IP avec presque aucune latence d'entrée après avoir flashé le firmware USBridge, suffisamment rapide pour jouer avec une manette. Tailscale fonctionne sur la carte elle-même, donc elle est accessible de n'importe où sans redirection de port ; le son joue dans les deux sens, et FEC (correction d'erreur en avant) reconstruit les paquets perdus, donc l'image reste claire sur Wi-Fi et sur Internet. Le firmware pour le NanoKVM, Radxa Zero 3W et Radxa Cubie A7Z est sur la [page de l'Agent matériel](https://www.usbridge.io/hardware-agent/).

## FAQ

<details>
<summary><b>Est-ce que USBridge fonctionne avec Moonlight et Sunshine ?</b></summary>

Oui. L'Agent embarque le streamer Sunshine open-source, donc le client Moonlight standard s'y connecte. Vibepollo (un fork Sunshine avec Apollo intégré) et punktfunk sont également intégrés et changent en un clic.
</details>

<details>
<summary><b>Y a-t-il un streamer Moonlight matériel ?</b></summary>

Oui. Un USBridge KVM 2.0, ou un Radxa Zero 3W/3E, Radxa Cubie A7Z ou Sipeed NanoKVM flashé avec le firmware USBridge, est un hôte GameStream compatible Sunshine pour tout ce qui est sur son entrée HDMI : un PC, PS5, Xbox ou Switch. Il stream à 1080p 60 FPS avec audio vers le client Moonlight standard, sans logiciel sur la source. Voir [Streamer Moonlight matériel](https://www.usbridge.io/moonlight-hardware-streamer/).
</details>

<details>
<summary><b>Quel streamer est le plus rapide sur mon PC ?</b></summary>

Cela dépend du GPU, du pilote et du réseau. Le benchmark intégré exécute Sunshine, RustShine, Vibepollo et punktfunk sur votre propre matériel et réseau et les compare. Voir [Sunshine vs Apollo vs Vibepollo vs Punktfunk](https://www.usbridge.io/sunshine-vs-apollo/).
</details>

<details>
<summary><b>Quels GPU sont pris en charge pour l'encodage ?</b></summary>

NVIDIA NVENC, AMD AMF, Intel QSV et VAAPI sur Linux. Les machines virtuelles et les PC sans encodeur GPU utilisent H.264 logiciel (OpenH264).
</details>

<details>
<summary><b>Qu'est-ce qui est gratuit et qu'est-ce qui nécessite Pro ?</b></summary>

La couleur 4:4:4, HDR10, PyroWave, les manettes de jeu, le microphone, MIDI et le passthrough USB brut sont gratuits. Les tablettes Wacom avec pression et inclinaison, et le firmware KVM matériel (19 $ à vie par appareil, évaluation gratuite de 24 h), sont Pro.
</details>

<details>
<summary><b>Puis-je transformer un Sipeed NanoKVM ou une carte Radxa en IP-KVM ?</b></summary>

Oui. Flashez le firmware USBridge depuis la [page de l'Agent matériel](https://www.usbridge.io/hardware-agent/). Vous obtenez un accès BIOS/UEFI, des médias virtuels ISO et IMG, des instantanés Btrfs immuables, une vidéo à 60 FPS, de l'audio et du passthrough USB. Les cartes Radxa ont besoin d'un dongle de capture HDMI vers USB.
</details>

<details>
<summary><b>Ai-je besoin de redirection de port ?</b></summary>

Non. Les connexions passent par Tailscale en peer-to-peer, avec traversée NAT automatique.
</details>

<details>
<summary><b>Puis-je partager l'accès à un ordinateur avec quelqu'un d'autre ?</b></summary>

Oui. Invitez des personnes par e-mail avec un rôle et une date de fin ; les invités rejoignent via USBridge et n'ont pas besoin de compte Tailscale.
</details>

## Ressources & Licence

<table>
  <tr>
    <td width="33%" valign="top">
      <b>Développement & Feuille de route</b><br>
      Je maintiens un tableau de bord public pour suivre toutes les fonctionnalités prévues, les mises à jour architecturales et les calendriers de publication.<br><br>
      <a href="https://github.com/orgs/USBridge-Technologies/projects/3">Voir la feuille de route en direct</a>
    </td>
    <td width="33%" valign="top">
      <b>Liens du projet</b><br>
      <ul>
        <li><a href="https://usbridge.io">Site officiel</a></li>
        <li><a href="https://discord.com/invite/xqQ6ybkfWS">Discord (Tests bêta & Bugs)</a></li>
        <li><a href="https://www.reddit.com/r/USBridge/">Reddit</a></li>
        <li><a href="https://www.youtube.com/@KVMUSBridge">YouTube</a></li>
        <li><a href="https://www.patreon.com/USBridge_Technologies">Soutien Patreon</a></li>
      </ul>
    </td>
    <td width="33%" valign="top">
      <b>Licence (GPLv3)</b><br>
      Ce projet est sous licence <b>GPLv3</b>. Le client multi-plateforme intègre le code de <code>moonlight-common-c</code> (également GPLv3).<br><br>
      <a href="LICENSE">Voir le fichier de licence</a>
    </td>
  </tr>
</table>