# Specifica Tecnica e Architetturale: Alternativa User-Space a Logi Options+ per Logitech MX Master 3S

## Stato dell’implementazione

La specifica originale raccoglie obiettivi e proposte. Per installazione, comandi e preset distribuiti usa il [README](README.md#mappa-del-progetto).

| Area | Implementazione corrente |
| --- | --- |
| Applicazioni | [SwiftUI e AppKit](mac-app/MXControl.swift) su Mac, [Win32](src/windows/ui.rs) su Windows e [CLI Rust](src/main.rs) per le operazioni comuni. Su Mac l’app opera come agente nella sola barra dei menu (`LSUIElement` e policy `.accessory`, con icona bundle `assets/AppIcon.icns` e glifo dedicato), avvio silenzioso e [LaunchAgent per utente](mac-app/LoginItem.swift) in `~/Library/LaunchAgents/local.mxcontrol.mac.plist` per `~/Applications`. Su Windows parte nascosta nell’area di notifica (`Shell_NotifyIconW`, icona dedicata `assets/mx-control.ico` incorporata via `build.rs`), nasconde la finestra su `WM_CLOSE`, porta in primo piano l’istanza attiva al doppio lancio e gestisce l’[avvio automatico per utente](src/windows/autostart.rs) in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` con aggiornamento automatico del percorso portatile. |
| Profili | [Mac](mac-app/Controls.swift) salva le assegnazioni in `UserDefaults`. [Windows](src/windows/profiles.rs) le salva in `windows.json` nella cartella dati dell’utente. Il preset Mac adatta Finder, Istantanea schermo e la rotellina per Safari, Chrome ed Edge. Il cambio scheda usa Automazione verso il browser. |
| Tasti e accordi su Mac | AppKit osserva gli eventi disponibili all’account standard. [Il volume e il muto](mac-app/Chords.swift) possono usare CoreAudio senza catturare gli eventi. Gli accordi che bloccano o riscrivono i clic e lo scorrimento usano un event tap attivo. |
| Commutazione del mouse | [MagSpeed](src/mouse.rs) usa il comando HID++ `ChangeHost` e cambia l’host associato al mouse. [Flow](src/flow.rs) è una connessione TCP avviata da Windows verso il Mac, con PIN SPAKE2 e sessione Noise. Il mouse resta associato al Mac e vengono inoltrati i suoi eventi. |

### Verifiche e prove aperte

- **Monterey Intel, account standard e MX Master 3S Bluetooth.** L’app si apre dal Finder. Il mouse è rilevato e la CLI legge e applica i valori di puntatore e scorrimento. Il test dell’accordo volume ha modificato e ripristinato il livello dell’uscita integrata. L’apertura non esclusiva di `IOHIDDeviceOpen` ha restituito `not permitted`. La rilevazione del dispositivo tramite AppKit o IOKit e l’apertura del canale HID++ sono verifiche distinte. [IOHIDDeviceOpen](https://developer.apple.com/documentation/iokit/1588670-iohiddeviceopen)
- **Cambio canale.** L’utente ha verificato il passaggio Windows → Mac con MagSpeed. Mac → Windows via Bluetooth è bloccato su questo account dall’accesso HID++. Resta da provare il ritorno via Logi Bolt con un ricevitore già abbinato.
- **Flow.** I test di protocollo coprono abbinamento e inoltro. Sul Mac è stata verificata la generazione del PIN in locale. L’utente ha riportato scarsa fluidità sul PC e le macro Windows che dipendono da HID++ richiedono il mouse collegato direttamente. Una prova al bordo con entrambi i computer resta aperta.
- **Rotellina laterale e monitor.** Il cambio scheda è stato confermato in Chrome sul secondo display dopo il consenso ad Automazione. Dentro Fogli Google la rotazione scorreva anche la pagina. Il monitor globale AppKit osserva gli eventi in copia e macOS ha rifiutato la creazione di un tap attivo limitato allo scorrimento con l’account standard. Con la rotella grande premuta, il preset sposta il puntatore fra i [monitor fisici](mac-app/Displays.swift) e usa la disposizione impostata in macOS. L’azione è stata verificata su Monterey in entrambe le direzioni tra i due monitor dell’account standard mediante Core Graphics. Le azioni per gli [Spazi](mac-app/Spaces.swift) rimangono disponibili per il tasto sotto il pollice. Nella prova su Monterey, la navigazione diretta tra Spazi poteva richiedere Mission Control. [Monitoraggio eventi AppKit](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/EventOverview/MonitoringEvents/MonitoringEvents.html)
- **Servizio silenzioso, avvio automatico e icona dedicata.** Su Windows 11 sono stati verificati `cargo fmt --check`, `cargo check --locked --tests`, `cargo clippy --locked --tests`, la generazione della risorsa Win32 `.res` in `build.rs` (linkata per x64 e ARM64 e verificata con `LoadImageW`), e il caricamento nativo di tutti gli 8 formati di `assets/mx-control.ico` via `CreateIconFromResourceEx`; anche `mac-app/Info.plist` e `assets/AppIcon.icns` sono stati validati strutturalmente. Restano aperte: (1) l’esecuzione completa di `cargo test --locked` e `cargo build --locked --release` con toolchain MSVC/CI (su questo PC non è presente un compilatore C locale per `hidapi`) e la prova interattiva su Windows 11 di area di notifica, chiusura su X, riattivazione al doppio lancio e avvio al login dopo spostamento dell’eseguibile portatile; (2) la compilazione del bundle macOS (`mac-app/build.sh`, inclusa la compatibilità Swift 5.7) e la verifica su macOS Monterey con account standard di `LSUIElement` / `.accessory` (assenza dal Dock, focus finestra, scorciatoie Modifica, `NSOpenPanel`, riapertura da Finder e avvio al login tramite `~/Library/LaunchAgents/local.mxcontrol.mac.plist`).

## 1. Panoramica e Obiettivi Architetturali
Il presente documento definisce le specifiche funzionali, i protocolli hardware a basso livello e i vincoli di sistema operativo per progettare e sviluppare un'applicazione desktop cross-platform (**Windows 11** e **macOS 12 Monterey o successivi**) dedicata alla gestione avanzata del mouse **Logitech MX Master 3S** (connesso via Bluetooth Low Energy o ricevitore Logi Bolt).

### Vincolo Architetturale Primario (Zero-Admin / User-Space Only)
* **Nessun privilegio elevato:** L'applicazione NON deve richiedere privilegi di Amministratore (UAC su Windows, `sudo` / password admin su macOS) né in fase di installazione/esecuzione iniziale, né durante il runtime.
* **Nessun driver Kernel / System Extension:** È vietato l'uso di driver `.sys` (Windows), Kernel Extensions (`.kext`), DriverKit o daemon globali (`/Library/LaunchDaemons` o Servizi Windows). Tutto deve operare rigorosamente nel contesto dell'utente loggato (*User-Mode*).

---

## 2. Analisi di Fattibilità Tecnica e Rischi "Trascurati" (OS Deep-Dive)

Questa sezione risolve i dubbi architetturali critici relativi all'accesso hardware HID++ su BLE e all'intercettazione degli input senza privilegi di amministratore.

### 2.1 Accesso al Protocollo Proprietario HID++ 2.0 in User-Space (BLE vs Logi Bolt)
Il Logitech MX Master 3S utilizza il protocollo proprietario **Logitech HID++ 2.0** (e successive estensioni 4.x) per configurare DPI, SmartShift, inversione rotelle, lettura batteria, diversione dei tasti e cambio host (Easy-Switch).

* **Connessione tramite Ricevitore USB Logi Bolt (VID `0x046D`, PID `0xC548`):**
  * Il dongle espone più interfacce USB HID. Le interfacce Mouse/Tastiera standard sono bloccate in modo esclusivo dal sistema operativo per motivi di sicurezza, **ma** il dongle espone una *Vendor-Defined HID Collection* specifica (Usage Page `0xFF00` o `0xFF43`) dedicata ai report HID++ (Short `0x10`, Long `0x11`).
  * **Windows 11 (`hid.dll` / Win32 HID API):** Consente l'apertura in lettura/scrittura (`CreateFile` con `FILE_SHARE_READ | FILE_SHARE_WRITE`) delle collection Vendor-Defined da un normale processo utente **senza UAC**.
  * **macOS 12+ (`IOHIDManager`):** L’implementazione prova ad aprire la collezione USB vendor-defined in modo non esclusivo (`kIOHIDOptionsTypeNone`). L’esito con Logi Bolt su Monterey e account standard è una prova aperta.

* **Connessione diretta Bluetooth Low Energy (BLE - PID `0xB034`):**
  * Su BLE, MX Master 3S comunica tramite **HOGP (HID Over GATT Profile, UUID `0x1812`)**. Qui risiede una criticità fondamentale tra i due OS:
  * **Windows 11:** Il driver di sistema `HidBthLE` mappa le caratteristiche GATT Report in collezioni HID standard. Le collezioni Vendor-Defined HID++ (`UsagePage >= 0xFF00`) sono accessibili tramite le classiche API Win32 `HidD_*` / `WriteFile` / `ReadFile` (o `Windows.Devices.HumanInterfaceDevice`) direttamente in user-space, **senza privilegi admin**. *(Nota: l'accesso GATT diretto all'UUID `0x1812` tramite API WinRT BLE è bloccato da Windows, bisogna obbligatoriamente passare dallo stack Win32 HID).*
  * **macOS 12+:** il driver Bluetooth espone il dispositivo a `IOHIDManager`. Sul Mac Monterey verificato la collezione è rilevabile e `IOHIDDeviceOpen` richiede Monitoraggio input. L’accesso ai report presuppone che l’apertura sia riuscita. Il bundle distribuito usa la firma ad hoc.

### 2.2 Permessi macOS (TCC) vs Privilegi di Amministratore
È essenziale distinguere tra *privilegi di amministratore UNIX (`root`)* e *consenso utente TCC (Transparency, Consent, and Control)* su macOS 12+:

1. **Cattura e invio di eventi.** [Gli accordi attivi](mac-app/Chords.swift) controllano sia l’autorizzazione alla lettura sia quella all’invio di eventi prima di creare il tap. [Flow](mac-app/Flow.swift) usa monitor AppKit e pannelli di cattura e verifica il risultato delle operazioni sul puntatore.
2. **Monitoraggio input e HID++.** [La CLI](src/main.rs) controlla `IOHIDCheckAccess` prima di aprire il canale HID++ Bluetooth. Sul Mac di prova l’account standard non può sbloccare il pannello Sicurezza e Privacy. Un profilo gestito può consentire all’utente standard di autorizzare il monitoraggio per un’app specifica. [Controllo dei permessi tramite profili Apple](https://developer.apple.com/documentation/devicemanagement/privacypreferencespolicycontrol/services-data.dictionary/identity)
3. **Automazione.** Il cambio scheda usa il consenso per inviare Apple Events al browser, distinto dai permessi del tap e di HID++. Dopo un aggiornamento del bundle ad hoc, verifica le autorizzazioni se una funzione protetta smette di rispondere. [Automazione su macOS](https://support.apple.com/guide/mac-help/mchl108e1718/mac)

### 2.3 Limitazioni User-Space su Windows 11 (UIPI - User Interface Privilege Isolation)
* Su Windows 11, un processo in user-space (`Medium Integrity Level`) può usare `SetWindowsHookEx(WH_MOUSE_LL)` e `SendInput` senza alcun permesso speciale.
* **Il limite strutturale (UIPI):** Quando la finestra in primo piano appartiene a un processo eseguito *Come Amministratore* (`High Integrity Level`, es. Task Manager, Terminale Admin, Regedit) o quando appare il prompt UAC:
  1. Gli hook `WH_MOUSE_LL` e `SendInput` del nostro processo user-space **vengono silenziati da Windows** (le macro tastiera/mouse iniettate non funzioneranno dentro finestre Admin).
  2. **Il nostro vantaggio competitivo tramite HID++:** Se invece di intercettare i tasti via OS usiamo il comando HID++ *Button Diversion* (il mouse invia la pressione del tasto come pacchetto dati Vendor-Defined anziché come click HID standard), riceveremo comunque l'evento di pressione anche sopra finestre Admin, ma non potremo iniettare scorciatoie da tastiera (`SendInput`) verso quella specifica finestra elevata. *(Nota: aggirare UIPI richiede `uiAccess=true` nel manifest + firma digitale + installazione in `C:\Program Files`, il che viola il requisito Zero-Admin).*

---

## 3. Mappatura Hardware e Funzionalità Complete (Logitech MX Master 3S)

### 3.1 Identificativi Hardware
* **Vendor ID (VID):** `0x046D` (Logitech)
* **Product ID (PID) BLE:** `0xB034`
* **Product ID (PID) via Logi Bolt:** `0xC548` (Ricevitore) -> Device Index `0x01`..`0x06` (ID interno modello `0x4082` / MX Master 3S).

### 3.2 Controlli Fisici del Dispositivo (Input Mappabili)
1. **Tasto Sinistro & Destro:** Click primari (switch silenziosi).
2. **Rotella Principale MagSpeed (Verticale):**
   * Scorrimento elettromagnetico a 2 modalità: *Ratchet* (a scatti magnetici) e *Free-Spin* (inerziale libero).
   * **Middle Click:** Pressione verticale della rotella.
3. **Tasto Mode Shift (Top Button dietro la rotella):** Di default commuta meccanicamente/elettronicamente tra Ratchet e Free-Spin, ma è completamente rimappabile via software.
4. **Rotella Laterale Pollice (Thumb Wheel - Orizzontale):** Sensore Hall analogico/relativo ad alta risoluzione (non ha click fisico, emette delta continui positivi/negativi).
5. **Tasti Laterali Avanti (Forward) e Indietro (Back):** Posizionati sopra l'incavo del pollice.
6. **Tasto Gesti (Gesture Button / Thumb Rest Button):** Nascosto nella base d'appoggio in gomma del pollice.
7. **Sensore Ottico Darkfield 8K:** Risoluzione da **200 a 8000 DPI** regolabile a step di **50 DPI**.
8. **Tasto Easy-Switch (Sul fondo):** Commuta tra Host 1, Host 2, Host 3 (non intercettabile per macro d'uso quotidiano, ma controllabile via software tramite comando HID++ `Change Host`!).

### 3.3 Tabella Feature HID++ 2.0 Richieste (Discovery Dinamico Obbligatorio)
In HID++ 2.0, gli indici delle feature in tabella *non sono fissi*: l'applicazione deve interrogare la Feature `0x0000` (`IRoot`) passando il **Feature ID** a 16-bit per ottenere il `Feature Index` runtime sul dispositivo.

| Feature ID | Nome Feature HID++ | Funzionalità Abilitata nell'App |
| :--- | :--- | :--- |
| `0x0000` | `IRoot` | Discovery degli indici delle feature e versione protocollo. |
| `0x0001` | `IFeatureSet` | Enumerazione completa di tutte le feature supportate dal firmware. |
| `0x0003` | `DeviceInformation` | Lettura versione firmware, serial number, hardware ID. |
| `0x1004` | `UnifiedBattery` | Stato batteria in percentuale (%), livello e stato di carica USB-C (notifiche asincrone). |
| `0x1B04` | `ReprogControlsV4` | **Cuore della rimappatura:** Elenca i Control ID (`CID`), permette il *Diverting* (dirottamento in user-space) dei tasti e il *RawXY Reporting* per i gesti con il mouse. |
| `0x2110` / `0x2111` | `SmartShift` (`3G` / `Tunable`) | Configurazione ruota MagSpeed: modalità fissa (Ratchet / Free-Spin), attivazione **SmartShift** automatico, soglia di velocità per sgancio automatico (1-50) e forza magnetica/coppia (*Torque* se supportata dalla rev firmware). |
| `0x2121` | `HiResWheel` | Abilitazione scorrimento verticale ad alta risoluzione (moltiplicatore 8x/12x), inversione direzione nativa hardware. |
| `0x2150` | `ThumbWheel` | Gestione rotella del pollice: modalità nativa vs *Diverted* (invia pacchetti raw per zoom, volume, cambio tab, timeline video), inversione, touch/proximity status. |
| `0x2201` | `AdjustableDPI` | Lettura range DPI (200-8000, step 50) e scrittura DPI attivo istantaneo. |
| `0x1814` | `ChangeHost` | **Cruciale per Multi-PC (Flow):** Legge il numero di host accoppiati (1-3) e ordina al mouse di commutare immediatamente connessione Bluetooth/Bolt verso l'Host $N$ senza premere il pulsante fisico sotto il mouse! |
| `0x1815` | `HostsInfo` | Legge i nomi descrittivi (es. il nome Bluetooth del Mac o del PC Windows) salvati nella memoria interna del mouse per i 3 slot Easy-Switch. |

---

## 4. Specifica Funzionale Completa (Parità Logi Options+ & Oltre)

### 4.1 Personalizzazione Tasti e Motore Gesti (Gesture Engine)
Quando un tasto (es. *Gesture Button*, `CID 0x00C3`) viene impostato in modalità `Diverted` + `RawXY` tramite `0x1B04`:
1. Alla pressione del tasto, il mouse non invia alcun click al sistema operativo, ma invia un report HID++ di `Button Down` e inizia a streammare i delta $(dX, dY)$ grezzi del sensore.
2. **Macchina a stati del Gesture Engine:**
   * Se il tasto viene rilasciato entro una soglia di movimento $\sqrt{\Delta X^2 + \Delta Y^2} < T_{\text{move}}$ (es. 40 count a 1000 DPI, scalato dinamicamente in base ai DPI attuali!): esegue l'**Azione Singolo Click** (es. Mission Control su macOS / Task View su Windows).
   * Se il movimento supera la soglia $T_{\text{move}}$ lungo uno dei 4 assi cardinali (Su, Giù, Sinistra, Destra - o 8 assi opzionali con diagonali, miglioramento rispetto a Options+!):
     * **Modalità Trigger Singolo:** Esegue un comando discreto (es. *Cambio Desktop Virtuale a Sinistra/Destra*).
     * **Modalità Continua / Scrubbing (Continuous Gesture):** Finché il tasto è premuto, i delta $(dX, dY)$ modulano continuamente un valore (es. *Volume su/giù*, *Luminosità schermo*, *Zoom +/-*, *Scrubbing Timeline Video* tramite invio graduato di frecce/scroll).

### 4.2 Gestione Avanzata Rotelle (Scroll Engine)
* **Rotella Verticale MagSpeed:**
  * Controllo Hardware: Toggle Ratchet / Free-Spin, attivazione SmartShift con slider di sensibilità (soglia di sgancio).
  * **Smooth Scrolling Software (Opzionale):** Su macOS, le rotelle non-Apple vengono trattate come scroll a righe discrete (`line-based`), risultando scattose rispetto al Magic Trackpad. Il nostro motore deve intercettare/generare eventi `CGEventCreateScrollWheelEvent2` in modalità `kCGScrollEventUnitPixel` applicando una curva di interpolazione cubica/inerziale configurabile (accelerazione, attrito, durata coda) e permettendo di **separare la direzione dello scroll naturale del mouse da quella del Trackpad integrato del MacBook** (problema storico di macOS!).
* **Thumb Wheel (Rotella Orizzontale):**
  * Modalità Standard: Scroll orizzontale fluido.
  * Modalità Contestuale (via Diversion `0x2150`): Cambio Tab browser (`Ctrl+Tab` / `Ctrl+Shift+Tab`), Zoom (`Ctrl + Scroll`), Regolazione dimensione pennello (Photoshop: `[` e `]`), Navigazione Timeline (Premiere/DaVinci), Controllo Volume/Media.

### 4.3 Profili Applicativi Dinamici (Per-App Profiles)
L'applicazione deve monitorare a impatto zero (< 0.1% CPU, event-driven e non in polling!) il cambio della finestra attiva in primo piano:
* **Windows 11:** `SetWinEventHook` con `EVENT_SYSTEM_FOREGROUND` -> risoluzione del path eseguibile tramite `GetWindowThreadProcessId` + `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW` (funziona in user-space anche per leggere il nome dei processi elevati!).
* **macOS 12+:** Osservatore su `NSWorkspace.shared.notificationCenter` per `NSWorkspace.didActivateApplicationNotification` -> lettura del `bundleIdentifier` (es. `com.adobe.Photoshop`, `com.microsoft.VSCode`).
* **Comportamento al cambio App:**
  * Switch istantaneo in memoria della mappa azioni tasti/gesti/thumbwheel.
  * *Opzionale (Miglioramento rispetto a Options+):* Cambio automatico dei **DPI hardware** e della modalità **SmartShift/Ratchet** per singola app (es. 800 DPI + Ratchet fisso in CAD/Photoshop per precisione al pixel; 2400 DPI + SmartShift in VS Code/Browser).

### 4.4 Motore Azioni & Macro (Action Executor)
* Click Mouse, Modificatori + Click (es. `Cmd+Click`), Scorciatoie da tastiera singole o sequenze Macro con ritardi temporizzati.
* Controlli Media di sistema (Play/Pause, Next, Mute, Volume, Luminosità).
* Azioni OS Native:
  * **Windows 11:** Virtual Desktop Left/Right (`Ctrl+Win+Left/Right` o API COM `IVirtualDesktopManager`), Task View (`Win+Tab`), Snap Windows, Emoji Picker, Cattura schermo.
  * **macOS 12+:** Mission Control, App Exposé, Passaggio tra Scrivanie/Spaces, Launchpad, Mostra Scrivania, Screenshot.
* Esecuzione Script/CLI User-Space (es. lancio script `.sh`, `.ps1`, AppleScript, HTTP Webhook locale per Home Assistant / StreamDeck).
* **Radial Menu / Action Ring (Alternativa migliorata a Logi Actions Ring):** Menu radiale overlay in GPU/UI leggera che appare sotto il cursore alla pressione di un tasto, permettendo di selezionare fino a 8 azioni personalizzate con un micro-movimento del polso.

---

## 5. Architettura Multi-Device e "Seamless Switch" (Alternativa Superiore a Logi Flow)

Questa sezione descrive la proposta iniziale. Il [percorso Flow distribuito](README.md#passaggio-al-bordo-tra-mac-e-windows) usa indirizzo e PIN e inoltra solo gli eventi del mouse. Il cambio radio è disponibile separatamente tramite MagSpeed sulle connessioni con accesso HID++.

Logi Flow in Options+ soffre storicamente di alta latenza sul bordo dello schermo, disconnessioni frequenti, dipendenza da servizi background pesanti e fallimenti su subnet complesse. Ecco come progettare un sistema **radicalmente superiore**, interamente in user-space.

### 5.1 Come funziona lo Switch Hardware + Rete
L'MX Master 3S può essere accoppiato contemporaneamente fino a **3 Host** (slot Easy-Switch 0, 1, 2), mescolando liberamente BLE e ricevitori Logi Bolt.

```
[PC A: Windows 11 (Host Slot 0)] <====== LAN / TLS 1.3 (mDNS + QUIC/TCP) ======> [PC B: macOS 14 (Host Slot 1)]
       |                                                                                 |
  (1) Cursore tocca bordo destro                                              (3) Posiziona cursore a sinistra (X=1, Y_norm)
  (2) Invia comando HID++ 0x1814 (SetHost = 1) al Mouse                       (4) Il Mouse si riconnette via BLE/Bolt in ~150-400ms
  (2b) Invia pacchetto RPC "ENTER_EDGE(Y=0.45)" a PC B via LAN
  (2c) Parcheggia/nasconde il proprio cursore locale
```

### 5.2 Protocollo di Rete Peer-to-Peer (Zero-Cloud)
1. **Discovery & Pairing:**
   * Annuncio automatico su LAN locale tramite **mDNS / DNS-SD** (es. `_openmxflow._udp.local.`), con fallback su **IP/Hostname manuale** (fondamentale su VPN aziendali, Wi-Fi Guest con Client Isolation parziale o VLAN diverse dove Logi Flow fallisce miseramente!).
   * **Sicurezza (mTLS):** Pairing iniziale tramite codice PIN a 6 cifre o QR Code che scambia certificati X.509 auto-firmati (Mutual TLS 1.3, stile *Syncthing* o *LocalSend*). Nessun server cloud esterno, zero telemetria.
   * **Porte Firewall User-Space:** Su Windows 11, aprire una socket in ascolto su LAN fa apparire il prompt del Windows Defender Firewall. *Attenzione:* su PC aziendali bloccati, autorizzare una regola inbound richiede Admin. **Workaround Architetturale:** Supportare connessioni outbound verso un nodo *Relay locale* o usare **UDP Hole Punching / WebRTC DataChannel locale** o consentire all'utente di specificare quale dei due PC (quello personale non bloccato, es. il Mac) fa da Server TCP/QUIC in ascolto, mentre il PC Windows aziendale effettua solo una connessione *Outbound* persistente (che non richiede MAI privilegi di amministratore né regole firewall inbound!).

2. **Edge Detection & Pre-Warming:**
   * **Topologia Multi-Monitor:** L'utente dispone graficamente i rettangoli dei monitor del PC A e del PC B (supportando risoluzioni e scaling DPI diversi; le coordinate di attraversamento vengono normalizzate in percentuale $[0.0, 1.0]$ lungo il bordo condiviso).
   * **Anti-Accidental Trigger (Corner Resistance / Velocity Gate):** Opzioni configurabili:
     * *Velocity Threshold:* Passa solo se il cursore colpisce il bordo con velocità $V > V_{\min}$ o spinge contro il bordo per $T$ millisecondi (es. 80ms) accumulando "pressione" virtuale ($dX > 150\text{px}$).
     * *Modifier Hold:* Passa solo se si tiene premuto `Ctrl` (o il *Gesture Button* del mouse!).
     * *Hotkey Istantanea:* Scorciatoia da tastiera o gesto del mouse per saltare istantaneamente all'altro PC al centro dello schermo senza dover trascinare il cursore fino al bordo.

3. **Il Segreto per Abbattere la Latenza (Virtual HID Forwarding Pre-Connect):**
   * Quando il mouse riceve il comando HID++ `0x1814 (ChangeHost)`, la rinegoziazione radio Bluetooth Low Energy impiega fisiologicamente **200ms - 600ms** (con ricevitore Logi Bolt scende a **~50-120ms**). In Logi Flow questo causa un fastidioso "congelamento" sul bordo appena entrati nel secondo PC.
   * **Ottimizzazione:** Nell'istante esatto dell'attraversamento, il PC B sposta subito il cursore nella posizione d'ingresso usando `SendInput` (Win) / `CGWarpMouseCursorPosition` (macOS).
   * **Bonus Tastiera Condivisa (KVM Software):** Se l'utente possiede anche una tastiera Logitech compatibile HID++ (es. MX Keys / MX Mechanical), l'app può inviare `0x1814` simultaneamente sia al mouse che alla tastiera! Se invece l'utente usa la tastiera integrata del laptop A, il PC A può catturare la tastiera a basso livello e **inoltrare i tasti via rete TLS al PC B** (stile *Barrier / Deskflow*), offrendo una funzionalità che nemmeno Logi Options+ permette con tastiere non-Logitech!

4. **Clipboard Condivisa e File Drop (User-Space):**
   * Sincronizzazione on-demand o automatica degli appunti (Testo semplice, HTML, Immagini PNG/dib).
   * Trasferimento file P2P su socket TLS con barra di progresso: su Copia (`Ctrl+C`/`Cmd+C`) di file in Esplora Risorse / Finder, viene inviato solo il *manifest* (metadati nome/dimensione) all'altro PC; lo streaming effettivo dei byte su rete LAN parte solo quando l'utente preme `Ctrl+V`/`Cmd+V` nella cartella di destinazione (tramite Virtual File Promises / `NSPasteboardItemDataProvider` su macOS e `IDataObject` / `CFSTR_FILEDESCRIPTOR` o cartella staging temporanea in `%LocalAppData%\Temp` su Windows).

---

## 6. Decisioni Architetturali Raccomandate (Risposta ai Punti Aperti)

Di seguito le scelte ingegneristiche ottimali per risolvere i tre punti lasciati aperti.

### 6.1 Stack Tecnologico Consigliato: **Rust (Core Daemon) + Tauri v2 (UI On-Demand)**
Evitare categoricamente **Electron** (Logi Options+ usa un'architettura multi-processo Electron/CEF + Agent C++ che consuma regolarmente **300-600 MB di RAM** in background).

* **Perché Rust per il Backend / Core Engine:**
  * Consumo di RAM del processo residente in background: **< 12 MB**; utilizzo CPU a riposo: **0.0%** (puramente event-driven).
  * Sicurezza della memoria garantita a compile-time (fondamentale per un processo che gestisce socket di rete LAN e parsing continuo di byte binari HID++).
  * Ecosistema maturo per Windows e macOS: crate `hidapi` (con backend nativi `win32` e `macos-iokit`), `windows-rs` (binding ufficiali Microsoft per Win32 HID/Hooks/UI), `objc2` / `core-graphics` / `core-foundation` per macOS (`CGEventTap`, `NSWorkspace`), `tokio` + `rustls` + `mdns-sd` per il motore di rete Flow.
* **Perché Tauri v2 (con Frontend leggero React/Svelte/SolidJS) con pattern "Headless Tray":**
  * **Pattern Fondamentale:** La WebView della GUI (`WebView2` preinstallata in Windows 11, `WKWebView` nativa in macOS 12+) **NON deve rimanere aperta in memoria quando la finestra di configurazione è chiusa**.
  * A regime gira **solo il binario Rust puro nella System Tray / Menu Bar** (~8-15 MB di RAM). Quando l'utente clicca "Configura Mouse" dall'icona Tray, Tauri istanzia la finestra WebView per l'editing visuale; alla chiusura della finestra, la WebView viene **distrutta completamente** liberando il 100% della memoria grafica.

### 6.2 Strategia di Distribuzione (Portable vs User-Space Installer)

La risposta tecnica varia tra i due sistemi operativi a causa dei meccanismi di sicurezza OS:

| Piattaforma | Scelta Raccomandata | Motivazione Tecnica Critica |
| :--- | :--- | :--- |
| **Windows 11** | **Dual-Mode: `.exe` Singolo Portable + Modalità "Self-Install" in `%LocalAppData%`** | Su Windows 11 un singolo `.exe` portable funziona alla perfezione senza installazione (WebView2 è già integrato nell'OS). Offrire un pulsante in-app *"Installa nel profilo utente e avvia con Windows"* che copia l'eseguibile in `%LocalAppData%\Programs\<AppName>\` e crea una chiave in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` + shortcut nel Menu Start (`%AppData%\Microsoft\Windows\Start Menu`). Zero UAC, 100% pulito. |
| **macOS 12+** | **Bundle `.app` distribuito in `.dmg` / `.zip` da trascinare in `~/Applications`** | Su macOS un binario "portable" eseguito direttamente da `~/Downloads` attiva **App Translocation (Gatekeeper Path Randomization)**: macOS esegue l'app da un mount point randomizzato read-only (`/private/var/folders/...`), rompendo l'auto-avvio al login e **facendo perdere i permessi TCC di Accessibilità ad ogni riavvio**! L'app deve rilevare al primo avvio se si trova in Translocation o in `Downloads` e offrire di spostarsi automaticamente in `~/Applications/<AppName>.app` (cartella utente che **non richiede password di Amministratore**, a differenza di `/Applications`), registrandosi per il login tramite `SMAppService.mainApp` (macOS 13+) o `LaunchAgents` utente in `~/Library/LaunchAgents/`. |

### 6.3 Elenco dei Miglioramenti Concreti rispetto a Logi Options+ (USP del Prodotto)

1. **Zero-Admin & Enterprise Friendly:** Funziona su laptop aziendali blindati dove Logi Options+ è impossibile da installare a causa del blocco UAC / Admin.
2. **Impronta Risorse Ultraleggera (~10 MB RAM vs ~500 MB di Options+):** Nessuna WebView residente in background, nessun servizio updater invasivo.
3. **100% Offline, Zero Cloud, Zero Telemetria:** Nessun account utente richiesto, nessun blocco delle funzionalità senza internet.
4. **Configurazione "As-Code" Esportabile e Versionabile (JSON / TOML):** Tutte le configurazioni e i profili sono salvati in un singolo file umano-leggibile (`config.toml` o `profiles.json`), esportabile, backuppabile su Git/Dotfiles e modificabile anche a mano con *hot-reload* istantaneo.
5. **Flow su Reti Complesse (Outbound-Only Mode & IP Diretto):** Funziona tra PC Windows aziendale (con firewall inbound bloccato e VPN attiva) e Mac personale grazie alla connessione TLS *outbound-only* e configurazione IP statico opzionale, oltre al bonus dell'inoltro tastiera (software KVM).
6. **DPI e SmartShift per Singola Applicazione:** Cambio automatico di risoluzione sensore (200-8000 DPI) e modalità rotella (Ratchet/Free-Spin) al cambio finestra (funzione assente o limitata in Options+).
7. **Separazione Scroll Naturale su macOS:** Permette lo scroll tradizionale sul mouse MX Master 3S mantenendo lo *Scroll Naturale* attivo sul Trackpad del MacBook, con motore di *Smooth Scrolling* a livello di pixel personalizzabile.
8. **Gesti a 8 Direzioni + Modificatori Layer:** Tasto Gesti utilizzabile anche come tasto "Fn/Layer" per moltiplicare le funzioni della rotella principale, della rotella pollice e di tutti gli altri tasti (es. `Gesture Button + Rotella Principale = Zoom`, `Gesture Button + ThumbWheel = Luminosità`).

---

## 7. Architettura Software Modulares (Blueprint per Coding Agents)

Il progetto deve essere strutturato come workspace modulare (es. Cargo Workspace in Rust) con netta separazione tra logica cross-platform e astrazione OS:

```text
mx-userspace-suite/
├── crates/
│   ├── hidpp-protocol/       # Implementazione pura protocollo HID++ 2.0 (no dipendenze OS)
│   │   ├── transport.rs      # Framing pacchetti Short (7B: 0x10) e Long (20B: 0x11)
│   │   ├── discovery.rs      # IRoot (0x0000) & IFeatureSet (0x0001) caching
│   │   └── features/         # Moduli per 0x1004, 0x1B04, 0x2111, 0x2121, 0x2150, 0x2201, 0x1814
│   │
│   ├── hal-transport/        # Accesso User-Space agli endpoint HID (BLE & Logi Bolt)
│   │   ├── windows_hid.rs    # Enumerazione SetupAPI + ReadFile/WriteFile overlapped su UsagePage 0xFF00/0xFF43
│   │   ├── macos_iokit.rs    # IOHIDManager matching VID 0x046D, gestione riconnessione sleep/wake BLE
│   │   └── device_manager.rs # Hotplug detection, gestione stato connessione multipla
│   │
│   ├── os-integration/       # Trait unificato `PlatformBackend` con implementazioni separate
│   │   ├── windows/          # WH_MOUSE_LL (solo se necessario), SendInput, SetWinEventHook (App focus)
│   │   └── macos/            # CGEventTap, SmoothScroll Pixel Engine, NSWorkspace focus, TCC Permission Checker
│   │
│   ├── core-engine/          # Macchina a stati centrale
│   │   ├── profile_router.rs # Matching finestra attiva -> Profilo -> Layer corrente
│   │   ├── gesture_fsm.rs    # Riconoscimento Click vs Drag 4/8-vie vs Continuous Scrubbing (DPI-normalized)
│   │   └── config_store.rs   # Parsing/Validazione TOML/JSON + File Watcher per hot-reload
│   │
│   └── flow-net/             # Modulo Multi-PC Seamless Switch
│       ├── discovery.rs      # mDNS-SD + Manual Peer Registry
│       ├── transport_tls.rs  # Client/Server mTLS 1.3 (modalità Outbound-friendly per bypass Firewall Windows)
│       ├── edge_tracker.rs   # Calcolo geometria bordi multi-monitor, coordinate normalizzate, velocity gate
│       └── clipboard_sync.rs # Sincronizzazione testo/immagini/file on-demand
│
└── apps/
    └── desktop-ui/           # Applicazione Tauri v2 (System Tray daemon + On-demand WebView UI)
        ├── src-tauri/        # Ciclo di vita Tray, distruzione WebView su Close, Wizard permessi TCC macOS
        └── ui/               # Interfaccia visuale (mappa SVG interattiva MX Master 3S, editor layout Flow, curve scroll)
```

---

## 8. Specifiche del Protocollo Binario HID++ 2.0 (Riferimento Rapido Implementativo)

I coding agent dovranno implementare il framing esatto dei pacchetti HID++:

### 8.1 Formato dei Pacchetti HID++
* **Short Message (7 byte totali)** - Report ID `0x10`:
  `[ 0x10 | DeviceIndex | FeatureIndex | (FunctionID << 4) | SoftwareID | Param0 | Param1 | Param2 ]`
* **Long Message (20 byte totali)** - Report ID `0x11`:
  `[ 0x11 | DeviceIndex | FeatureIndex | (FunctionID << 4) | SoftwareID | Param0 ... Param15 ]`

* **Regole critiche sui campi:**
  * `DeviceIndex`:
    * Su **Bluetooth Low Energy (BLE)** diretto: vale **`0xFF`** (oppure `0x00` su alcune revisioni BLE; testare `0xFF` con fallback `0x00` alla prima query `IRoot`). *Nota importante su BLE:* su trasporto GATT BLE a volte il Report ID (`0x11`) è implicito nella caratteristica GATT su macOS IOKit o presente come primo byte su Windows HID; verificare `HidP_GetCaps` (`OutputReportByteLength == 20`).
    * Su **Ricevitore Logi Bolt**: vale **`0x01` .. `0x06`** per i dispositivi accoppiati (`0xFF` interroga il ricevitore stesso).
  * `SoftwareID`: Un identificatore a 4-bit (`0x01`..`0x0F`, es. `0x0A`) scelto dalla nostra app. **È fondamentale:** permette di distinguere le risposte alle *nostre* richieste dalle notifiche broadcast asincrone del mouse (che hanno `SoftwareID == 0x00`, come gli eventi di pressione di un tasto `Diverted` o cambio batteria!).

### 8.2 Sequenza di Inizializzazione Dispositivo (Handshake State Machine)
Ad ogni connessione o risveglio dallo standby del mouse (evento molto frequente su BLE dopo qualche minuto di inattività! **Il mouse resetta lo stato `Diverted` dei tasti quando va in deep sleep!**):
1. **Ping Protocollo:** Inviare `IRoot (0x00)` -> `GetProtocolVersion` (Func `0x01`). Se il dispositivo è addormentato risponderà con errore HID++ `0x8F` o andrà in timeout; attendere la notifica di wake-up wireless.
2. **Feature Table Lookup:** Risolvere e mettere in cache la mappa `FeatureID (u16) -> FeatureIndex (u8)` per `0x1004`, `0x1B04`, `0x2110`/`0x2111`, `0x2121`, `0x2150`, `0x2201`, `0x1814`.
3. **Applicazione Stato Hardware Corrente:**
   * Impostare DPI tramite `0x2201` (`SetSensorDPI`).
   * Impostare modalità SmartShift e soglia tramite `0x2111` (`WriteRatchetControlMode`).
   * Impostare HiResWheel / Inversione tramite `0x2121`.
   * Impostare diversione dei `CID` personalizzati (es. Gesture Button `0x00C3`, Mode Shift `0x00C4`, Back `0x0053`, Forward `0x0056`) tramite `0x1B04` (`SetControlReporting` con bit `divert = 1`, `rawXY = 1` per i tasti con gesti).
   * Impostare diversione ThumbWheel tramite `0x2150` se il profilo attivo mappa azioni custom sulla rotella laterale.

---

## 9. Piano di Sviluppo Iterativo (Milestones per Coding Agents)

Per ridurre i rischi tecnici, lo sviluppo deve procedere in 5 fasi sequenziali verificabili:

* **Milestone 1 — User-Space HID++ PoC (CLI):**
  Sviluppare un binario CLI in Rust (senza admin su Win 11 e macOS 12+) che rileva l'MX Master 3S sia su BLE (`0xB034`) che su Logi Bolt (`0xC548`), legge la percentuale batteria (`0x1004`), cambia i DPI (`0x2201`), commuta la rotella MagSpeed (`0x2111`), intercetta in console la pressione + `RawXY` del Gesture Button (`0x1B04`) e testa il cambio host software (`0x1814`).
* **Milestone 2 — Input Injection, Gesti & Smooth Scroll:**
  Implementare `os-integration` su Windows e macOS (incluso check guidato per il permesso Accessibilità TCC su macOS), la FSM dei gesti a 4/8 direzioni, lo *Smooth Scrolling* con inversione indipendente su macOS e il rilevamento event-driven dell'applicazione in primo piano.
* **Milestone 3 — Configurazione TOML, Profili Per-App & Headless Tray:**
  Integrare lo schema di configurazione locale hot-reloadable, il cambio automatico di profilo/DPI/SmartShift per singola app e il daemon System Tray / Menu Bar a basso consumo (< 15 MB RAM).
* **Milestone 4 — Flow Multi-PC Engine (mTLS + Outbound Mode):**
  Implementare il pairing mTLS su LAN, la topologia bordi multi-monitor, lo switch automatico combinato (`Edge Trigger -> RPC TLS + HID++ 0x1814 ChangeHost`) e la sincronizzazione Clipboard.
* **Milestone 5 — Tauri v2 On-Demand GUI & Packaging User-Space:**
  Costruire l'interfaccia visuale per configurare il mouse, l'auto-relocation in `~/Applications` con firma/notarizzazione Apple su macOS e il dual-mode Portable / `%LocalAppData%` installer su Windows 11.
