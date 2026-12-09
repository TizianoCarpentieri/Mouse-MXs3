# Lavorare su MX Control

Prima di intervenire, leggi la [mappa del progetto](README.md#mappa-del-progetto) e le fonti della parte che modifichi.

- **Account standard su macOS.** Per tasti, gesti e accordi usa le API della sessione quando bastano. Tratta l’accesso HID++ Bluetooth, la cattura attiva degli eventi e Automazione come capacità distinte. Per verificare, apri il bundle su Monterey con l’account standard e controlla che [la CLI](src/main.rs) segnali correttamente l’accesso HID++ mentre [le macro](mac-app/Controls.swift) continuano a funzionare.
- **Preset e profili salvati.** Quando porti un preset da [Windows](src/windows/profiles.rs) al [Mac](mac-app/Controls.swift), verifica un profilo nuovo e uno della versione precedente con assegnazioni personali, macro in pausa e un’assegnazione eliminata. Conserva le scelte salvate e usa le azioni native della piattaforma.
- **Rotellina nei browser.** Verifica con la rotellina fisica lo scorrimento semplice e il cambio scheda con ⌥ in un foglio scorrevole. Se modifichi l’opzione della barra, verifica anche Chrome a schermo intero sul secondo monitor con la barra dei menu visibile.
- **Pacchetti macOS.** Per le modifiche a Swift o al bundle, compila con `mac-app/build.sh target/release/mx-control` e apri il bundle installato dal Finder. La compilazione su un runner recente verifica la build di quel runner. Per la compatibilità con Monterey controlla anche la compilazione con Swift 5.7 e l’avvio su Monterey quando è disponibile.

Prima di chiudere una modifica sostanziale aggiorna le istruzioni d’uso nel README e le osservazioni verificate nella [specifica tecnica](specifica_tecnica_mx_master_3s_user_space_suite.md#stato-dellimplementazione). Mantieni visibili le prove ancora aperte. Registra qui una regola solo quando una scoperta cambia il modo di lavorare sul progetto e indica come verificarla. Aggiorna la mappa se cambia il ruolo o il percorso di una fonte.
