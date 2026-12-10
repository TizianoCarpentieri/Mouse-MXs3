# MX Control

MX Control configura Logitech MX Master 3S con l’account corrente. Include app native per Windows e macOS con macro e gesti, una CLI Rust per il firmware e Flow per passare dal Mac al PC.

## Mappa del progetto

- [App Mac](#app-mac), [Windows](#sul-pc-windows-11) e [Flow](#passaggio-al-bordo-tra-mac-e-windows) per installazione e uso.
- [Compilazione](#compilazione) e [workflow CI](.github/workflows/check.yml) per build e verifiche.
- [Preset Mac](mac-app/Controls.swift) e [preset Windows](src/windows/profiles.rs) per assegnazioni iniziali e profili salvati.
- [Specifica tecnica](specifica_tecnica_mx_master_3s_user_space_suite.md#stato-dellimplementazione) per architettura, vincoli verificati e prove aperte. [Istruzioni di lavoro](AGENTS.md) per manutenzione e regressioni da controllare.

## Passaggio al bordo tra Mac e Windows

1. Lascia l’MX Master 3S abbinato al **Mac** e collega entrambi i computer alla stessa rete locale.
2. Nel Mac apri **MX Control → Flow**, scegli dove si trova il PC e fai clic su **Avvia Flow**. L’app mostra l’**Indirizzo Mac** e il **PIN** a sei cifre.
3. Apri **MX Control** su Windows. Digita indirizzo e PIN nei rispettivi campi e fai clic su **Collega al Mac**.
4. Sul Mac spingi il puntatore oltre il lato scelto del monitor principale. Per tornare attraversa il bordo da cui sei entrato sul PC. Sul mouse puoi anche usare **Ctrl + ⌥ + clic** per riprendere il controllo dal Mac.

Il PIN è valido mentre Flow è attivo. Dopo ripetuti tentativi errati, riavvia Flow sul Mac per ottenere un nuovo PIN. La voce **Codice per la versione precedente** mostra l’invito lungo usato dalle vecchie build Windows. Il pulsante di copia scrive negli appunti del Mac.

Flow inoltra movimento, clic e rotelle con una sessione cifrata Noise. L’abbinamento con PIN usa uno scambio SPAKE2, confermato dal canale cifrato. Il PC apre la connessione verso il Mac. Il mouse rimane sul canale Bluetooth del Mac durante tutto il passaggio, quindi l’opzione Flow funziona anche quando macOS blocca HID++ Bluetooth. Nel caso di disconnessione l’app rilascia la cattura e prova a rilasciare i pulsanti remoti eventualmente premuti. Windows può rifiutare l’input nelle finestre eseguite come amministratore. [SendInput e isolamento UIPI](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput)

Flow usa i bordi dei monitor principali e condivide il mouse. Tastiera, appunti e cambio radio automatico sono fuori da questo percorso. La connessione usa un indirizzo IPv4 locale del Mac. Se il PC non raggiunge quell’indirizzo, verifica la rete e scegli nel menu **Indirizzo del Mac** l’interfaccia raggiungibile dal PC.

## Accordi con la rotella principale

| Tasto tenuto premuto | Azione |
| --- | --- |
| Destro | Gira la rotella per scorrere le finestre con Alt+Tab su Windows o le app con ⌘ Tab su Mac. Rilascia il destro per confermare. |
| Laterale Indietro | Gira la rotella per alzare o abbassare il volume. Premi la rotella per attivare o disattivare il muto. |
| Laterale Avanti | Gira la rotella per inviare Ctrl + scorrimento. Su Mac abilita il gesto con Ctrl in **Accessibilità → Zoom**. [Zoom di macOS](https://support.apple.com/guide/mac-help/mchl779716b8/mac) |

I clic brevi conservano la propria azione quando non formano un accordo. Puoi attivare o disattivare gli accordi e il cambio canale in **Mouse e rotelle** su Windows e in **Puntatore e scroll** su Mac. Su Mac il volume e il muto funzionano con l’account standard se l’uscita audio li supporta. In questa modalità l’app in uso riceve anche lo scorrimento. Per cambiare app con il destro o usare lo zoom con il laterale Avanti, su Monterey autorizza **MX Control** in **Preferenze di Sistema → Sicurezza e Privacy → Privacy**, sia in **Accessibilità** sia in **Monitoraggio input**, poi esci dall’app e riaprila. Nelle versioni più recenti trovi queste voci in **Impostazioni di Sistema → Privacy e sicurezza**. Se usi contemporaneamente un altro mouse, anche i suoi eventi possono partecipare a un accordo.

### Cambio computer con MagSpeed

Abbina il **Mac al canale 1** e **Windows al canale 2**. Tieni premuto per almeno **0,55 s** il tasto sopra la rotella, poi rilascia. L’app Windows invia al mouse il cambio verso il canale 1, l’app Mac verso il canale 2. Il clic breve conserva il cambio modalità della rotella. Su Mac il cambio via MagSpeed richiede l’accesso HID++ al mouse. Se macOS blocca HID++ su Bluetooth, premi brevemente **Easy-Switch** sotto il mouse per cambiare canale, oppure usa **Flow** per passare al bordo via rete locale. [Guida Logitech a Easy-Switch](https://support.logi.com/hc/en-us/articles/5218056588311-Getting-Started-MX-Master-3S)

## App Mac

Estrai il pacchetto [macOS Intel](dist/MX-Control-macOS-Intel.zip) o [macOS Apple Silicon](dist/MX-Control-macOS-AppleSilicon.zip), sposta **MX Control.app** in `~/Applications` e aprila con un doppio clic nel Finder. Per raggiungere la cartella Applicazioni del tuo account usa **Vai → Vai alla cartella** e digita `~/Applications`. Il bundle include il componente HID++ e parte con l’account corrente, senza Terminale o credenziali di amministratore. Richiede Monterey o successivo. All’avvio l’app resta in background nella sola barra dei menu in alto (senza icona nel Dock e senza aprire finestre): fai clic sull’icona del mouse nella barra dei menu e scegli **Apri MX Control** (oppure riapri l’app dal Finder) per aprire la configurazione.

In **Tasti e macro** scegli a sinistra il tasto da modificare. A destra seleziona **Clic breve**, **Pressione lunga**, oppure una delle quattro direzioni. Quindi apri il menu dell’azione già presente o premi **Aggiungi azione**. **Prova** esegue le azioni della scheda selezionata e ogni modifica si salva da sola.

Le pressioni lunghe durano almeno 0,45 secondi e le macro partono al rilascio. Per i gesti, tieni il tasto premuto, muovi il mouse e rilascia.

| Controllo | Clic breve | Pressione lunga | Movimento con il tasto premuto |
| --- | --- | --- | --- |
| Laterale Indietro | Clic originale | Apri Finder | Personalizzabile |
| Laterale Avanti | Clic originale | Apri Istantanea schermo | Personalizzabile |
| Clic della rotella | Clic centrale normale | — | ↑ Mission Control, ↓ Exposé, ← monitor di sinistra, → monitor di destra |
| Sotto il pollice | Mission Control | Mostra Scrivania | ↑ Mission Control, ↓ Exposé, ← Spazio precedente, → Spazio successivo |
| Rotellina del pollice | Cambia scheda in Safari, Chrome ed Edge. Scorre in orizzontale nelle altre app. | — | Con la rotella centrale premuta, sposta il puntatore fra i monitor. |
| Sopra la rotella | Cambio modalità MagSpeed del mouse | Personalizzabile se rilevato | Personalizzabile se rilevato |

Con il browser in primo piano, gira la **rotellina laterale** verso l’alto per andare alla scheda di destra e verso il basso per quella di sinistra. Il browser può ricevere anche lo scorrimento orizzontale originale, per esempio dentro Fogli Google. Al primo cambio scheda consenti a MX Control di controllare il browser in **Privacy → Automazione**. [Automazione su macOS](https://support.apple.com/guide/mac-help/mchl108e1718/mac)

Per passare al monitor fisico accanto, **tieni premuta la rotella grande come un pulsante e gira la rotellina laterale**. Verso l’alto sposti il puntatore sul monitor di destra, verso il basso su quello di sinistra. Puoi anche tenere premuta la rotella grande, spostare tutto il mouse a destra o sinistra e rilasciare. MX Control segue la disposizione dei monitor nelle preferenze di macOS. Il tasto sotto il pollice conserva Mostra Scrivania e i gesti per gli Spazi. [Disporre i monitor su macOS](https://support.apple.com/guide/mac-help/mh40768/mac)

Il tasto nascosto sotto il pollice si associa al primo evento **Tasto 6** inviato da macOS. Puoi usare **Rileva tasto** per un altro numero. Se su Bluetooth il tasto compare solo sul canale HID++ protetto, l’app non riceve la pressione con i permessi attuali. **Mappa del mouse** mostra anche i due clic principali, Easy-Switch e l’interruttore. Per lo zoom puoi impostare Ctrl + rotella in **Puntatore e scroll → Apri Zoom di macOS**. [Gesti Apple](https://support.apple.com/en-gb/102482) · [Controlli e rotelle dell’MX Master 3S](https://support.logi.com/hc/en-us/articles/8335872639767-Getting-Started-MX-Master-3S-for-Mac) · [Zoom di macOS](https://support.apple.com/guide/mac-help/mchl779716b8/mac)

Con **+** puoi aggiungere un’altra assegnazione e limitarla a una singola app. Le azioni possono aprire app, cartelle o siti, eseguire un comando in **Comandi Rapidi**, oppure attendere prima del passaggio successivo. L’aggiornamento sostituisce le assegnazioni di fabbrica dei laterali e aggiunge i preset dei browser dove non ci sono conflitti con le assegnazioni salvate.

Il clic originale arriva anche all’app in uso. Se interferisce con una macro, seleziona un modificatore. Mentre l’MX Master 3S è collegato, un altro mouse con gli stessi numeri dei tasti può attivare quelle macro. Le macro assegnano azioni ai gesti del mouse. Pinch e rotazione multitouch rimangono gesti del trackpad. [Monitoraggio eventi AppKit](https://developer.apple.com/library/archive/documentation/Cocoa/Conceptual/EventOverview/MonitoringEvents/MonitoringEvents.html)

In **Puntatore e scroll** puoi regolare le velocità del mouse Bluetooth per la sessione corrente e gestire **Avvia automaticamente all’accesso**, attivo dal primo avvio tramite `~/Library/LaunchAgents/local.mxcontrol.mac.plist` (solo per l’account corrente, senza credenziali di amministratore e compatibile con Monterey e successivi). Se chiudi la finestra, MX Control rimane attivo in background nella barra dei menu; dall’icona in alto puoi riaprire la finestra, mettere in pausa le macro, attivare o disattivare l’avvio automatico oppure scegliere **Esci** per chiudere del tutto l’app.

## Terminale su Mac

Dopo la compilazione Rust, apri la CLI da questa cartella nel Terminale.

```bash
./target/release/mx-control
```

Il prompt accetta `help`, `esci` e questi comandi. Puoi passarli anche direttamente all’eseguibile.

| Comando | Risultato |
| --- | --- |
| `list` | Rileva l’MX Master 3S Bluetooth e i ricevitori Bolt. |
| `cursore` | Legge la velocità del puntatore per l’MX Master 3S Bluetooth. |
| `cursore 0.75` | Imposta la velocità del puntatore per il mouse. |
| `scroll` | Legge la velocità di scorrimento per il mouse. |
| `scroll 0.375` | Imposta la velocità di scorrimento per il mouse. |

`cursore` e `scroll` applicano un valore macOS da 0 a 3 al dispositivo Bluetooth, nella sessione corrente. Il valore può tornare alla preferenza di sistema dopo una riconnessione o un nuovo accesso. Il Mac con Monterey ha rilevato l’MX Master 3S e ha applicato e confermato entrambe le regolazioni senza modificare i permessi.

Su questo Mac, la configurazione avanzata del mouse via Bluetooth richiede che macOS abbia già autorizzato Monitoraggio input. Il programma controlla quel permesso prima di accedere alla connessione HID++. Un Logi Bolt già abbinato può dare accesso alla collezione USB dedicata. Questo percorso resta da provare con un ricevitore. [Permessi Logitech su macOS Monterey](https://support.logi.com/hc/en-001/articles/360023203954-Logitech-Options-permission-prompts-on-macOS-Monterey-macOS-Big-Sur-macOS-Catalina-and-macOS-Mojave)

## Sul PC Windows 11

Apri [MX Control per Windows x64](dist/mx-control-windows-x64.exe), oppure [la build ARM64](dist/mx-control-windows-arm64.exe) su un PC Windows con processore ARM. Sono eseguibili portatili senza installazione né privilegi di amministratore. All’avvio l’app rimane silenziosamente in background nell’area di notifica (vicino all’orologio, tra le icone nascoste), senza aprire la finestra principale né comparire nella barra delle applicazioni. Per aprire la configurazione fai clic sull’icona di MX Control nell’area di notifica (oppure avvia di nuovo l’eseguibile per portare in primo piano la finestra dell’istanza già attiva). Per usare tasti e macro, collega il mouse direttamente al PC via Bluetooth o con un Logi Bolt già abbinato.

1. Per abbinare il PC via Bluetooth, seleziona un canale libero con Easy-Switch. Tienilo premuto per tre secondi e scegli **MX Master 3S** nelle impostazioni Bluetooth. Conserva il canale del Mac per usare Flow. [Guida Logitech all’abbinamento](https://support.logi.com/hc/en-us/articles/5218056588311-Getting-Started-MX-Master-3S)
2. In **Tasti e macro** puoi vedere le assegnazioni iniziali o metterle in pausa. Per fare un gesto, tieni il tasto premuto, muovi il mouse e rilascia.
3. Scegli un controllo e un’attivazione. Lascia **Tutte le app** per un’assegnazione generale, oppure scrivi il nome dell’eseguibile, per esempio `explorer.exe`. Le assegnazioni di quell’app prevalgono per le singole attivazioni. Aggiungi, riordina o sostituisci le azioni. **Prova** esegue la macro selezionata e ogni modifica viene salvata in `%LOCALAPPDATA%\MX Control\windows.json`.

| Controllo | Assegnazioni iniziali Windows |
| --- | --- |
| Tasto sotto il pollice | Clic breve per la Visualizzazione attività, pressione di almeno 0,45 secondi per la scrivania, gesto a sinistra o destra per cambiare desktop |
| Laterale Indietro | Pressione lunga per aprire Esplora file |
| Laterale Avanti | Pressione lunga per aprire Cattura schermo |
| Rotellina del pollice | Scheda precedente o successiva in Edge, Chrome e Firefox. Scorrimento orizzontale nelle altre app |

L’aggiornamento aggiunge i preset per i laterali e la rotellina ai controlli senza assegnazioni personali, mantenendo lo stato di attivazione del profilo salvato.

Le macro possono eseguire scorciatoie come `Ctrl+C` o `Mute`, aprire un’app, un file, una cartella o un sito, e attendere tra due azioni. Tasti laterali, clic centrale, tasto MagSpeed e rotellina sono configurabili secondo le capacità indicate nella finestra. Per i tasti personalizzati il clic viene deciso al rilascio, così la stessa pressione può distinguere clic, pressione lunga e gesto. I clic principali restano disponibili durante tutta la configurazione.

Chiudendo la finestra (X), MX Control si nasconde e continua a funzionare in background nell’area di notifica; per uscire del tutto fai clic con il tasto destro sull’icona nell’area di notifica e scegli **Esci**. Dal menu dell’icona puoi anche mettere in pausa le macro o attivare e disattivare **Avvia all’accesso**. MX Control usa direttamente le notifiche HID++ dell’MX Master 3S. Durante l’uso delle macro, chiudi Logi Options+ se sta gestendo le assegnazioni dello stesso dispositivo. Windows può rifiutare le scorciatoie nelle finestre eseguite come amministratore. [SendInput e isolamento UIPI](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput)

In **Mouse e rotelle** leggi batteria, DPI, modalità MagSpeed e canali Easy-Switch, scegli una risoluzione supportata, regoli la soglia SmartShift e attivi o disattivi **Avvia automaticamente all’accesso di Windows**. L’opzione è attiva al primo avvio, salva la registrazione solo per l’utente corrente in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (senza privilegi di amministratore) e aggiorna automaticamente il percorso registrato se sposti l’eseguibile portatile in un’altra cartella e lo avvii dalla nuova posizione. **Flow da Mac** ospita il collegamento via rete. I comandi da terminale restano disponibili, per esempio `.\mx-control-windows-x64.exe status | Out-Host`. Con più interfacce puoi aprire la finestra passando `--endpoint` e, per Bolt, `--bolt-device` secondo i valori indicati da `list`.

## Comandi HID++

Questi comandi richiedono un canale HID++ accessibile e leggono o modificano le impostazioni del firmware.

| Comando | Risultato |
| --- | --- |
| `status`, `battery` | Stato della connessione e della batteria. |
| `dpi`, `dpi --valori`, `dpi 1200` | Legge, elenca o imposta la risoluzione hardware. |
| `wheel`, `wheel ratchet`, `wheel free` | Legge o imposta la modalità della rotella. |
| `wheel smart --soglia 20` | Imposta SmartShift con una soglia tra 1 e 49. |
| `gesture --secondi 15` | Mostra pressione, rilascio e movimento durante il tasto pollice. Ripristina la configurazione alla fine o con Ctrl+C. |
| `hosts`, `switch 2` | Elenca i canali Easy-Switch e invia una richiesta di passaggio a un canale abbinato. La riconnessione si verifica sul computer di destinazione. |
| `features` | Elenca le funzioni annunciate dal firmware. |

Con più interfacce usa il numero indicato da `list`, ad esempio `status --endpoint 1`. Se un ricevitore ha più MX Master 3S attivi, indica anche il suo slot con `--bolt-device 1`. Lo slot sul ricevitore e il canale Easy-Switch sono due impostazioni distinte.

## Compilazione

Con una toolchain Rust stabile e gli strumenti di compilazione locali, esegui `cargo build --release --locked` su macOS o Windows e `cargo test --locked` per i test di protocollo.

Su macOS, `mac-app/build.sh target/release/mx-control` crea il bundle con il binario Rust e Swift. Il bundle è firmato ad hoc per l’uso locale.

La [verifica GitHub Actions](https://github.com/TizianoCarpentieri/Mouse-MXs3/actions/workflows/check.yml) produce gli eseguibili e i bundle per entrambe le architetture di Windows e macOS.

Riferimenti tecnici. [HIDAPI](https://docs.rs/hidapi/latest/hidapi/) · [Comandi HID++ documentati in Solaar](https://github.com/pwr-Solaar/Solaar/blob/master/lib/logitech_receiver/settings_templates.py) · [Lettura di batteria, tasti e canali in Solaar](https://github.com/pwr-Solaar/Solaar/blob/master/lib/logitech_receiver/hidpp20.py)
