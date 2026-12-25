# USBridge Remote

<div align="center">
  <img src="./assets/banner6.svg" width="1400" alt="USBridge Remote: desktop remoto a bassa latenza e KVM-over-IP">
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

**USBridge Remote** è un ecosistema di **desktop remoto** e **KVM-over-IP** a bassa latenza: un client per Windows, macOS, Linux, Android, iOS e il browser, un agente host con uno streamer di giochi integrato **Sunshine / Moonlight**, e firmware IP-KVM per le schede **Radxa Zero 3W/3E**, **Radxa Cubie A7Z** e **Sipeed NanoKVM**. Combina **accesso BIOS a livello hardware** e **desktop remoto software** in un'unica interfaccia, con passthrough USB per gamepad, tablet Wacom, MIDI e microfoni, e networking P2P Tailscale senza port forwarding.

<div align="center">
  <img src="./assets/Functions.svg" width="1400" alt="Funzionalità di USBridge Remote: desktop remoto, streaming di giochi, passthrough USB, KVM hardware">
</div>


## Download

**Installer tutto-in-uno (Client + Agente, scegli uno o entrambi durante l'installazione):** [Windows x86_64 Setup (.exe)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-Windows-x86_64-Setup.exe) · [Windows ARM64 Setup (.exe)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-Windows-arm64-Setup.exe) · [macOS disk image (.dmg)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-macOS-arm64.dmg)

Su Windows, il driver del display virtuale dell'Agente (streaming senza monitor collegato) è una propria casella di controllo: selezionata per impostazione predefinita, deselezionata in una macchina virtuale senza una GPU reale, dove lo schermo della VM viene trasmesso. Dettagli nella [documentazione dell'Agente](agent/docs/README.md#platform-notes-from-the-top-level-readme).

Tutti i file sono nella [versione più recente](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest).

### Client
Il Client è l'interfaccia di controllo — installata sulla tua workstation o laptop (o eseguita direttamente nel tuo browser). Gestisce le connessioni, il desktop remoto live, il passthrough dei dispositivi virtuali e il registro degli snapshot.

| Piattaforma | Installer | Portatile | Pacchetti / Store |
| :--- | :--- | :--- | :--- |
| **Windows** x86_64 | [Setup (.exe)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-Windows-x86_64-Setup.exe) | [Portatile (.zip)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Windows-x86_64.zip) | — |
| **Windows** ARM64 (Snapdragon) | [Setup (.exe)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridge-Windows-arm64-Setup.exe) | [Portatile (.zip)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Windows-arm64.zip) | — |
| **macOS** Apple Silicon | [Disk image (.dmg)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-macOS-arm64.dmg) | — | — |
| **Linux** x86_64 | [Debian / Ubuntu (.deb)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Linux-x86_64.deb) · [Fedora / RHEL (.rpm)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Linux-x86_64.rpm) · [Arch (.pkg.tar.zst)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Linux-x86_64.pkg.tar.zst) | [AppImage](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Linux-x86_64.AppImage) | [APT · DNF · pacman · Flatpak repository](#install-from-the-terminal) · [Snap Store](https://snapcraft.io/usbridge-client) |
| **Android** ARM64 | [APK (auto-aggiornante)](https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeClient-Android-arm64-selfupdate.apk) | — | [Google Play](https://play.google.com/store/apps/details?id=io.usbridge.client) |
| **iOS / iPadOS** | — | — | [App Store](https://apps.apple.com/us/app/usbridge-client/id6787665935) |
| **Web browser** | — | [Apri web.usbridge.io](https://web.usbridge.io) | — |

### Installazione dal terminale

Un comando installa il Client e l'Agente. Su Linux, seleziona il pacchetto nativo per la tua distribuzione (apt su Debian/Ubuntu, dnf su Fedora/RHEL, pacman su Arch), e il pacchetto aggiunge il repository firmato di USBridge, così le app si aggiornano con il resto del sistema:

```sh
# Linux e macOS
curl -fsSL https://www.usbridge.io/install.sh | sh
# Solo Agente (una macchina a cui accedi solo da remoto)
curl -fsSL https://www.usbridge.io/install.sh | sh -s -- --agent
```

```powershell
# Windows (PowerShell)
irm https://www.usbridge.io/install.ps1 | iex
```

```sh
# Client dallo Snap Store (Ubuntu, e Arch con snapd dall'AUR)
sudo snap install usbridge-client
# Microfono, MIDI, gamepad, webcam, USB, Wi-Fi tune, unità esterne
for p in audio-record alsa joystick camera raw-usb network-manager network-observe hardware-observe removable-media; do sudo snap connect usbridge-client:$p; done
```

```sh
# Client dal repository Flatpak firmato di USBridge, qualsiasi distribuzione
flatpak install --user https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/main/scripts/flatpak/io.usbridge.Client.flatpakref
flatpak run io.usbridge.Client
```

<details>
<summary><b>Aggiungi manualmente il repository Flatpak</b></summary>

Il repository è firmato con la stessa chiave del repository APT, e `flatpak update` porta nuove versioni. Il runtime proviene da Flathub.

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak remote-add --user --if-not-exists usbridge https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/main/scripts/flatpak/usbridge.flatpakrepo
flatpak install --user usbridge io.usbridge.Client
```

Passare i dispositivi USB di questo computer alla macchina remota richiede i privilegi di root e funziona dal pacchetto `.deb`, `.rpm` o Arch, non dal Flatpak.
</details>

<details>
<summary><b>Aggiungi manualmente il repository APT (Debian / Ubuntu)</b></summary>

```sh
curl -fsSL https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/main/scripts/deb/usbridge-archive-keyring.gpg \
  | sudo tee /usr/share/keyrings/usbridge-archive-keyring.gpg >/dev/null
echo "deb [arch=amd64 signed-by=/usr/share/keyrings/usbridge-archive-keyring.gpg] https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download ./" \
  | sudo tee /etc/apt/sources.list.d/usbridge.list
sudo apt update && sudo apt install usbridge-client usbridge-agent
```

Un pacchetto `.deb`, `.rpm` o Arch scaricato imposta lo stesso repository quando lo installi.
</details>

🌐 **Zero-Install Web Client**: Nessuna installazione richiesta. Basta aprire [web.usbridge.io](https://web.usbridge.io) per connettersi istantaneamente. *(Nota: il client web opera con alcune limitazioni di funzionalità e prestazioni a causa della sandbox di sicurezza del browser e delle restrizioni di WebRTC. Per un'esperienza completa senza compromessi, utilizza le app native).* Il client web raggiunge un Agente tramite il suo nome Tailscale (`<name>.<tailnet>.ts.net`), per il quale Tailscale emette un certificato di cui i browser si fidano: accedi a Tailscale nell'Agente e utilizza un browser sulla stessa tailnet. Vedi la riga **Stato → Certificato** dell'Agente, o la [documentazione dell'Agente](agent/docs/README.md#platform-notes-from-the-top-level-readme) per dettagli. Un KVM USBridge serve anche il client web stesso a `https://<kvm>:9443/`.

## Agente

L'Agente viene eseguito sulla macchina target — il server o PC a cui desideri accedere da remoto. Cattura lo schermo e il suono, passa la tua tastiera, mouse e gamepad a quella macchina, e la connette tramite Tailscale.

<table>
  <tr>
    <!-- Left Column: Downloads Table -->
    <td valign="middle">
      <table>
        <tr>
          <th>Piattaforma</th>
          <th>Download</th>
        </tr>
        <tr>
          <td><b>Windows</b><br>x86_64</td>
          <td><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Windows-x86_64-Setup.exe">Setup (.exe)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Windows-x86_64.zip">Portatile (.zip)</a></td>
        </tr>
        <tr>
          <td><b>Windows</b><br>ARM64</td>
          <td><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Windows-arm64-Setup.exe">Setup (.exe)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Windows-arm64.zip">Portatile (.zip)</a></td>
        </tr>
        <tr>
          <td><b>macOS</b><br>Apple Silicon</td>
          <td><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-macOS-arm64.dmg">Disk image (.dmg)</a></td>
        </tr>
        <tr>
          <td><b>Linux</b><br>x86_64</td>
          <td><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Linux-x86_64.deb">Debian / Ubuntu (.deb)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Linux-x86_64.rpm">Fedora / RHEL (.rpm)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Linux-x86_64.pkg.tar.zst">Arch (.pkg.tar.zst)</a><br><a href="https://github.com/USBridge-Technologies/USBridge-Remote/releases/latest/download/USBridgeAgent-Linux-x86_64.AppImage">AppImage (portatile)</a></td>
        </tr>
      </table>
    </td>
    <!-- Right Column: Image -->
    <td valign="middle" width="450">
      <img src="./assets/agent-screenshot.svg" alt="Finestra dell'Agente USBridge: token di connessione, indirizzo Tailscale e stato dello streaming" width="100%">
    </td>
  </tr>
</table>

## Funzionalità

**Codifica accelerata dall'hardware:** NVIDIA **NVENC** · AMD **AMF** · Intel **QSV** · Linux **VAAPI** · più software **H.264 (OpenH264)** per VM e macchine senza un codificatore GPU

<table>
  <tr>
    <td width="33%" valign="top">
      <code>FUNZIONALITÀ DI BASE</code><br><br>
      <b>SUNSHINE OPEN-SOURCE</b><br>
      <i>Streaming di Giochi Standard</i><br><br>
      ✓ Streamer Sunshine open-source integrato<br>
      ✓ <a href="https://www.usbridge.io/sunshine-vs-apollo/">Streamer alternativi</a>: Vibepollo (fork di Sunshine con Apollo integrato, Windows) e punktfunk (compatibile con Moonlight, Windows e Linux), cambio con un clic<br>
      ✓ Benchmark integrato per confrontare Sunshine, RustShine, Vibepollo e punktfunk sul tuo hardware e rete<br>
      ✓ Accesso a desktop e giochi a bassa latenza<br>
      ✓ Appunti di file e testo bidirezionali<br>    
      ✓ Cambio di visualizzazione multi-monitor<br>
      ✓ Networking P2P Tailscale integrato<br>
      ✓ Accesso ospite: invita persone via e-mail con un ruolo e una data di fine<br>
      ✓ Supporto Wayland nativo (cattura senza prompt)
    </td>
    <td width="33%" valign="top">
      <code>+ FUNZIONALITÀ DI BASE</code><br><br>
      <b>USBRIDGE FREE</b><br>
      <i>Motore di Streaming basato su Rust</i><br><br>
      ✓ Protocollo remoto personalizzato per connessione istantanea<br>
      ✓ Passthrough di <a href="https://www.usbridge.io/usb-passthrough/">dispositivi periferici USB</a><br>
      ✓ Streaming adattivo ottimizzato per stabilità Wi-Fi<br>
      ✓ HDR10<br>
      ✓ Accuratezza del colore 4:4:4 senza perdita<br>
      ✓ Passthrough del microfono (client → host)<br>
      ✓ Passthrough del dispositivo MIDI (client → host)<br>
      ✓ Codifica GPU: NVENC, AMF, QSV, VAAPI<br>
      ✓ Software H.264 (OpenH264) per VM senza GPU<br>
      ✓ <a href="https://www.usbridge.io/pyrowave/">PyroWave</a> codec wavelet a bassa latenza (di Valve)<br>
      ✓ Gestione del display virtuale headless<br>
      ✓ Passthrough del controller gamepad a bassa latenza<br>
      ✓ Accesso client del browser web (nessuna installazione richiesta)<br>
      ✓ Accesso pre-login su Windows (inserimento sicuro delle credenziali)
    </td>
    <td width="33%" valign="top">
      <code>+ FUNZIONALITÀ DI BASE</code> <code>+ FUNZIONALITÀ FREE</code><br><br>
      <b>USBRIDGE PRO</b><br>
      <i>Flussi di lavoro professionali</i><br><br>
      ✓ Supporto per tablet Wacom con pressione e inclinazione (<a href="https://www.usbridge.io/macos-wacom-support/">anche su macOS</a>)<br>
      ✓ <a href="https://www.usbridge.io/hardware-agent/">Firmware KVM hardware</a> per Radxa Zero 3W/3E, Radxa Cubie A7Z e Sipeed NanoKVM: accesso BIOS/UEFI, media virtuali ISO, snapshot Btrfs ($19 vita per dispositivo, 24 ore di valutazione gratuita)<br>
      ✓ <a href="https://www.usbridge.io/moonlight-hardware-streamer/">Streamer hardware Moonlight</a> su quelle schede: qualsiasi sorgente HDMI (PC, PS5, Xbox, Switch) a Moonlight a 1080p 60 FPS, senza software sulla sorgente<br><br>
    </td>
  </tr>
</table>

## Avvio Veloce

1. **Installa l'Agente** sulla macchina a cui desideri accedere da remoto. Avvialo — mostrerà un token di connessione e un indirizzo Tailscale. Collega Tailscale se hai bisogno di accesso su Internet.

2. **Installa il Client** sulla tua workstation, laptop o telefono.

3. **Aggiungi una connessione** — inserisci l'indirizzo IP o Tailscale mostrato nella finestra dell'Agente. Ecco fatto.

<div align="center">
  <img src="./assets/QuickStart.svg" width="1400" alt="Avvio rapido di USBridge Remote: installa l'agente, installa il client, connettiti">
</div>

## Integrazione Hardware

<table>
  <tr>
   <td width="33%" valign="top">
      <b>Controllo BIOS a livello hardware</b><br>
      USBridge Remote si integra nativamente con l'appliance USBridge-KVM 2.0 per la gestione out-of-band, bare-metal prima dell'avvio del sistema operativo. È anche il primo streamer hardware Moonlight: il client Moonlight stock si accoppia con il KVM e trasmette qualsiasi sorgente HDMI (un PC o una console di gioco) senza software su di essa.<br><br>
      <a href="https://www.usbridge.io/hardware-agent?utm_campaign=readme-kvm&utm_medium=readme&utm_source=github#buy-usbridge-kvm-2-0"><img src="https://img.shields.io/badge/Buy-USBridge--KVM_2.0-2da44e?style=for-the-badge" alt="Acquista USBridge-KVM 2.0"></a>
    </td>
    <td width="33%" valign="top">
      <b>Firmware IP-KVM Fai-da-te</b><br>
      Flashare il firmware ufficiale su una scheda compatibile (Radxa Zero 3W/3E, Radxa Cubie A7Z) con un dongle di acquisizione HDMI-to-USB per costruire il tuo IP-KVM. Su un <b>Sipeed NanoKVM</b> sostituisce il firmware stock: video fluido a 60 FPS invece di un'immagine a scatti, audio e microfono, gamepad, passthrough USB e supporto Moonlight (<a href="https://www.usbridge.io/hardware-agent/">scarica il firmware</a>).<br><br>
      <a href="https://www.usbridge.io/hardware-agent"><img src="https://img.shields.io/badge/DOWNLOAD-DIY_FIRMWARE-007ec6?style=for-the-badge" alt="Ottieni il Firmware"></a>
    </td>
    <td width="33%" valign="top">
      <b>Dongle Hardware USB/IP (ESP32-S3)</b><br>
      Il passthrough USB software incontra un limite su macOS: non c'è un driver VHCI a cui collegarsi, quindi un tablet Wacom remoto (o altro dispositivo USB) non può essere presentato come hardware reale. Questo dongle si collega al Mac e fa in hardware ciò che <code>vhci-hcd</code> fa in software altrove — il dispositivo esportato si enumera con il proprio VID/PID, vincolato dal driver stesso di macOS.<br><br>
      <a href="esp32-acm/README.md"><img src="https://img.shields.io/badge/Open_Hardware-esp32--acm-f59e0b?style=for-the-badge" alt="firmware & docs esp32-acm"></a>
    </td>
  </tr>
</table>

### NanoKVM con firmware USBridge: 60 FPS invece di lag

<div align="center">
  <a href="https://www.youtube.com/watch?v=q8rX7o-Svqs"><img src="https://img.youtube.com/vi/q8rX7o-Svqs/maxresdefault.jpg" width="720" alt="Video: Sipeed NanoKVM flashato con firmware USBridge trasmette a 60 FPS con quasi nessun lag di input"></a>
  <br><br>
  <img src="https://img.shields.io/badge/1080p-60_FPS-2da44e?style=flat-square" alt="1080p 60 FPS">
  <img src="https://img.shields.io/badge/Tailscale-P2P-242424?style=flat-square&logo=tailscale&logoColor=white" alt="Tailscale P2P">
  <img src="https://img.shields.io/badge/Audio-sound_%2B_mic-007ec6?style=flat-square" alt="Audio: suono e microfono">
  <img src="https://img.shields.io/badge/FEC-packet_loss_recovery-f59e0b?style=flat-square" alt="FEC: correzione degli errori in avanti">
</div>

Un video di 2 minuti: un Sipeed NanoKVM con un forte lag in un laboratorio domestico diventa un KVM a 60 FPS su IP con quasi nessun lag di input dopo aver flashato il firmware USBridge, abbastanza veloce per giocare con un gamepad. Tailscale funziona sulla scheda stessa, quindi è raggiungibile da qualsiasi luogo senza port forwarding; il suono viene riprodotto in entrambe le direzioni, e FEC (correzione degli errori in avanti) ricostruisce i pacchetti persi, quindi l'immagine rimane pulita su Wi-Fi e su Internet. Il firmware per il NanoKVM, Radxa Zero 3W e Radxa Cubie A7Z è sulla [pagina Hardware Agent](https://www.usbridge.io/hardware-agent/).

## FAQ

<details>
<summary><b>USBridge funziona con Moonlight e Sunshine?</b></summary>

Sì. L'Agente include lo streamer Sunshine open-source, quindi il client Moonlight stock si connette ad esso. Anche Vibepollo (un fork di Sunshine con Apollo integrato) e punktfunk sono integrati e cambiano con un clic.
</details>

<details>
<summary><b>Esiste uno streamer hardware Moonlight?</b></summary>

Sì. Un USBridge KVM 2.0, o un Radxa Zero 3W/3E, Radxa Cubie A7Z o Sipeed NanoKVM flashato con firmware USBridge, è un host GameStream compatibile con Sunshine per qualsiasi cosa sul suo input HDMI: un PC, PS5, Xbox o Switch. Trasmette a 1080p 60 FPS con audio al client Moonlight stock, senza software sulla sorgente. Vedi [Streamer Hardware Moonlight](https://www.usbridge.io/moonlight-hardware-streamer/).
</details>

<details>
<summary><b>Quale streamer è il più veloce sul mio PC?</b></summary>

Dipende dalla GPU, dal driver e dalla rete. Il benchmark integrato esegue Sunshine, RustShine, Vibepollo e punktfunk sul tuo hardware e rete e li confronta. Vedi [Sunshine vs Apollo vs Vibepollo vs Punktfunk](https://www.usbridge.io/sunshine-vs-apollo/).
</details>

<details>
<summary><b>Quali GPU sono supportate per la codifica?</b></summary>

NVIDIA NVENC, AMD AMF, Intel QSV e VAAPI su Linux. Le macchine virtuali e i PC senza un codificatore GPU utilizzano software H.264 (OpenH264).
</details>

<details>
<summary><b>Cosa è gratuito e cosa necessita di Pro?</b></summary>

Il colore 4:4:4, HDR10, PyroWave, gamepad, microfono, MIDI e passthrough USB raw sono gratuiti. I tablet Wacom con pressione e inclinazione, e il firmware KVM hardware ($19 vita per dispositivo, 24 ore di valutazione gratuita), sono Pro.
</details>

<details>
<summary><b>Posso trasformare un Sipeed NanoKVM o una scheda Radxa in un IP-KVM?</b></summary>

Sì. Flashare il firmware USBridge dalla [pagina Hardware Agent](https://www.usbridge.io/hardware-agent/). Ottieni accesso BIOS/UEFI, media virtuali ISO e IMG, snapshot Btrfs immutabili, video a 60 FPS, audio e passthrough USB. Le schede Radxa necessitano di un dongle di acquisizione HDMI-to-USB.
</details>

<details>
<summary><b>Ho bisogno di port forwarding?</b></summary>

No. Le connessioni avvengono tramite Tailscale peer-to-peer, con traversata NAT automatica.
</details>

<details>
<summary><b>Posso condividere l'accesso a un computer con qualcun altro?</b></summary>

Sì. Invita persone via e-mail con un ruolo e una data di fine; gli ospiti si uniscono tramite USBridge e non necessitano di un account Tailscale.
</details>

## Risorse & Licenza

<table>
  <tr>
    <td width="33%" valign="top">
      <b>Sviluppo & Roadmap</b><br>
      Mantengo un dashboard pubblico per tracciare tutte le funzionalità pianificate, gli aggiornamenti architettonici e i programmi di rilascio.<br><br>
      <a href="https://github.com/orgs/USBridge-Technologies/projects/3">Visualizza la Roadmap Live</a>
    </td>
    <td width="33%" valign="top">
      <b>Link al Progetto</b><br>
      <ul>
        <li><a href="https://usbridge.io">Sito Ufficiale</a></li>
        <li><a href="https://discord.com/invite/xqQ6ybkfWS">Discord (Beta Testing & Bugs)</a></li>
        <li><a href="https://www.reddit.com/r/USBridge/">Reddit</a></li>
        <li><a href="https://www.youtube.com/@KVMUSBridge">YouTube</a></li>
        <li><a href="https://www.patreon.com/USBridge_Technologies">Supporto Patreon</a></li>
      </ul>
    </td>
    <td width="33%" valign="top">
      <b>Licenza (GPLv3)</b><br>
      Questo progetto è concesso in licenza sotto la <b>GPLv3</b>. Il client multi-piattaforma incorpora codice da <code>moonlight-common-c</code> (anch'esso GPLv3).<br><br>
      <a href="LICENSE">Visualizza il file LICENSE</a>
    </td>
  </tr>
</table>