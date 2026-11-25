# Piano: interfaccia "alla MinUI" con RetroArch nascosto

Stato: pronto, 2026-11-25. Handover da `aarkos-3f` ricevuto: il progetto è
gestito da questa sessione.

## Stato all'handover

- **Immagine più recente**: build `76b0c6aa5c67` (`out/`, 15:05), contiene
  tutto. Sulla scheda dell'utente ci sono ancora log di build più vecchie.
- **Verificato sul dispositivo**: udev, RetroArch con input "R36S", splash e
  tema RGUI M1, build id in `BOOT:/build.txt`, menu di sistema aperto con la
  vecchia build con ES ("menu open (3 paused, 1 game)").
- **Solo chroot/QEMU, da provare sul dispositivo**: ES rimosso e RetroArch
  come interfaccia, core `aarkos_launcher` e Tools su tty1,
  `CLOSE_CONTENT` dalla FIFO, fix del LED blu, chiavi
  `input_close_content_btn` / `input_exit_emulator_btn` (nomi non verificati
  alla lettera nel sorgente 1.22.2), nuovi log.
- **Log**: un solo formato. `BOOT:/logs/boot.log` (timeline `secondi |
  stadio | evento`), `system.log`, `retroarch.log`, `previous/`. Scrivere solo
  con `/usr/libexec/r36s/log <stadio> <messaggio>`; niente file di log nuovi.
  `logmsg()` di sysmenu scrive anche lì (stadio `sysmenu`).
- **Build**: `/root/r36s-build` è condivisa; non modificare `build.sh` mentre
  una build è in corso (bash lo legge a pezzi).
- **Marchio aArkOS**: palette pixel-art vaporwave dello splash S5 / tema RGUI
  M1 (`rootfs/rgui/aarkos.cfg`): cielo notturno `#0A1432`/`#281E64`, bordo
  `#3C78FF`, testo `#FAE6FA`, evidenziazione rosa `#FF96DC`, titoli ciano
  `#78FFFF`. Home e menu di sistema devono usare questa palette (oggi sysmenu
  usa un blu generico: va allineato). Bozze grafiche in `art/splash-options/` e
  `art/rgui-options/`.
- **Tempo di boot** ~19 s; candidati: `rc_parallel`, togliere `udev-settle`
  (fuori da questo piano).

## Obiettivo

RetroArch resta il **motore** (core da `apk`, audio, video, salvataggi) ma
l'utente non vede mai RGUI, salvo che lo chieda esplicitamente.

- **Home** (`aarkos-home`): la prima schermata. Lanciatore nativo a cartelle,
  nello stile di MinUI: Recenti → sistemi con giochi → giochi, più Tools.
- **Menu in gioco** = `r36s-sysmenu` (FN): Continua, Salva stato, Carica
  stato (slot + anteprima), Esci dal gioco, poi le impostazioni di sistema di
  oggi, e "Impostazioni avanzate" (apre RGUI).
- **Ripresa automatica**: uscita, sleep e spegnimento salvano lo stato; il
  gioco riparte da lì. In Home, "Recenti" in cima riprende l'ultimo gioco.

Esperienza ispirata a MinUI, ma **nessun codice di MinUI/MyMinUI/NextUI**
(MinUI e MyMinUI non hanno licenza, NextUI è PolyForm Noncommercial). Si
prendono le idee, il codice lo scriviamo noi.

Regole del progetto che valgono per tutti: testi sul dispositivo in inglese;
niente codice di retrocompatibilità o migrazione (build alpha); binari C
statici senza dipendenze (come `r36s-sysmenu`, `r36s-gamepad`).

## Architettura

```
inittab (tty1) ─> frontend (loop)
                    ├─ aarkos-home            DRM master, sceglie cosa avviare,
                    │                         scrive /run/r36s/launch ed esce
                    ├─ retroarch -L core rom  menu nascosto, stdin = FIFO comandi
                    └─ tool (*.sh)            su tty1, come oggi
r36s-sysmenu (servizio) ── FN: pausa tty1, disegna nel framebuffer,
                           comandi a RetroArch via /run/r36s/retroarch.cmd
```

### Contratti (da fissare nella Fase 0, poi non si cambiano senza accordo)

**C1. Libreria UI condivisa** `src/ui/` (estratta da `r36s-sysmenu.c`):

- `ui-draw`: canvas XRGB8888, `fill`, `rrect`, testo (`text`, `text_width`,
  `text_right`, `text_centre`), font generati da `tools/make-font.py`, palette
  (`C_PANEL`, `C_TEXT`, `C_ACCENT`... con i colori aArkOS indicati sopra). Più tardi: immagini PNG
  (decoder vendorizzato con licenza compatibile, es. `stb_image`, public
  domain/MIT) per anteprime e copertine.
- `ui-input`: apertura dei dispositivi per nome ("R36S Gamepad",
  "adc-keys"), `next_key` con repeat, FN come modificatore, attesa rilascio.
- `ui-kms`: (nuovo, per Home) output da DRM master: dumb buffer doppio,
  modeset, page flip; `present(canvas)`.
- `ui-status`: batteria, ora, RAM/zram, temperatura (oggi in sysmenu).
- Il menu di sistema continua a usare il suo "framebuffer preso in prestito"
  (GETFB2 + map) e la pausa di tty1, che restano in `src/sysmenu/`.

**C2. Home ↔ frontend** (`/run/r36s/launch`, una riga, poi Home esce con 0):

- `game<TAB><core><TAB><percorso rom>`: il frontend avvia
  `run-core <core> <rom>` e al ritorno riavvia Home.
- `tool<TAB><percorso script>`: eseguito su tty1 come oggi.
- `retroarch`: RetroArch senza gioco con il menu visibile ("Impostazioni
  avanzate" da Home).
- File assente all'uscita = Home riavviata (crash): il frontend la riavvia,
  con la stessa protezione "riparte troppo in fretta" di oggi.
- Stato persistente di Home: `/root/.config/aarkos/home.state` (posizione,
  sistema aperto) e `/root/.config/aarkos/recents` (una riga per gioco,
  `<core><TAB><rom>`, il più recente in cima, massimo 20). Recenti li scrive
  il frontend prima di avviare un gioco: un solo scrittore.

**C3. Menu di sistema ↔ RetroArch** (FIFO `/run/r36s/retroarch.cmd`, comandi
stdin di RetroArch). I comandi scritti mentre RetroArch è in pausa
(SIGSTOP) restano nella FIFO e vengono eseguiti alla ripresa: le azioni sul
gioco chiudono il menu e poi agiscono.

- Salva / Carica: comando di salvataggio/caricamento nello slot scelto
  (verificare in Fase 0 quali comandi esistono in RetroArch 1.22, per esempio
  `SAVE_STATE_SLOT n` / `LOAD_STATE_SLOT n`, altrimenti `STATE_SLOT_PLUS/MINUS`
  + `SAVE_STATE`).
- Esci dal gioco: `QUIT` (RetroArch esce, il frontend torna a Home; con il
  salvataggio automatico all'uscita).
- Impostazioni avanzate: `MENU_TOGGLE`.
- Power off / Restart / Sleep: prima il salvataggio dello stato, poi
  l'azione.
- Anteprima degli slot: la PNG che RetroArch salva accanto allo stato
  (`savestate_thumbnail_enable`).

**C4. Configurazione RetroArch** (`rootfs/retroarch.cfg`): menu nascosto
durante il gioco (nessun tasto apre RGUI), `savestate_auto_save` e
`savestate_auto_load`, `savestate_thumbnail_enable`, `stdin_cmd_enable`,
hotkey SELECT+... che restano (vedi la configurazione attuale).

## Fasi e lavoro in parallelo

### Fase 0: fondamenta (sequenziale, sessione principale)

1. `git init` locale del progetto più un commit iniziale (nessun remote). Serve
   perché ogni agente lavori in un proprio worktree e per poter confrontare e
   unire. Si esclude `out/`.
2. Lettura dell'handover di `aarkos-3f`: cosa è verificato, cosa no, stato
   della build.
3. Estrazione di `ui/` da `r36s-sysmenu.c` (C1) senza cambiare il
   comportamento; sysmenu ricompilato e ritestato in QEMU.
4. Ricerca su RetroArch 1.22 (agente di sola lettura, in parallelo ai punti
   1-3): elenco esatto dei comandi stdin, nomi dei file stato/anteprima,
   opzioni per nascondere il menu, comportamento di `QUIT` con
   `savestate_auto_save`, nomi esatti di `input_close_content_btn` /
   `input_exit_emulator_btn`. Risultato in `docs/retroarch-notes.md`.
   Completa C3 e C4.

### Fase 1: quattro agenti in parallelo (worktree separati, file disgiunti)

| Agente | Possiede | Compito |
|---|---|---|
| **A: Home** | `src/home/` | `aarkos-home`: `ui-kms`, liste (Recenti, sistemi da `systems.list` con giochi presenti, giochi con filtro estensioni), navigazione stile MinUI (L1/R1 pagina, lettera iniziale), Tools, "Advanced (RetroArch)"; scrive C2; `--preview <ppm>` per schermate di test |
| **B: Menu in gioco** | `src/sysmenu/` | sezione gioco: Continue, Save, Load con slot e anteprima PNG, Quit game via `QUIT`, Advanced via `MENU_TOGGLE`; salvataggio prima di Sleep/Power off/Restart (C3) |
| **C: Integrazione** | `rootfs/frontend`, `rootfs/retroarch.cfg`, `rootfs/run-core`, `build.sh`, `src/launcher/`, `rootfs/make-playlists` | ciclo frontend Home → gioco → Home (C2), scrittura di Recenti, configurazione RetroArch (C4), compilazione e installazione di Home, rimozione del core `aarkos_launcher` e di `make-playlists` se non servono più, README della partizione BOOT |
| **D: Test** | `tests/` | harness QEMU nel repo (oggi è nello scratchpad): bochs-display, gamepad e adc-keys finti, `fbgrab`, una "RetroArch finta" che legge la FIFO e registra i comandi; scenari: FN apre/chiude, salva/carica, quit → Home, recenti; screenshot PNG per la revisione |

Regole per gli agenti: leggere prima questo piano e la sezione "Stato
all'handover"; log solo con `/usr/libexec/r36s/log`; modificare solo i file che possiedono; `ui/` è in sola
lettura (se serve una funzione nuova la chiedono alla sessione principale);
niente build dell'immagine (`/root/r36s-build` è condiviso); compilare e
provare in una directory propria; finire con il riepilogo di cosa è testato e
cosa no.

### Fase 2: integrazione (sequenziale)

1. Unione dei worktree, controllo dei contratti, `/code-review` sulle modifiche.
2. Test QEMU completo (agente D).
3. Una build dell'immagine, quando `/root/r36s-build` è libera.
4. Prova sul dispositivo (utente): checklist in fondo.

### Fase 3: rifiniture (dopo la prova sul dispositivo)

Copertine o anteprime in Home, preferiti, ricerca, temi di colore, Wi-Fi nel
menu di sistema, uscita audio.

## Rischi e decisioni aperte

- **Comandi stdin di RetroArch**: se mancano i comandi per slot specifici,
  servono comandi relativi (`STATE_SLOT_PLUS/MINUS`) e la sessione deve tenere
  traccia dello slot corrente. Da chiarire in Fase 0.4.
- **Tempo di avvio**: RetroArch riparte a ogni gioco (1-2 s su RK3326?).
  Da misurare; se è troppo lento, si valuta di tenerlo aperto.
- **Copertine**: servono immagini sulla scheda (scraping escluso). Fase 3.
- **Visibilità di RGUI**: con il menu nascosto, se una configurazione rompe
  RetroArch l'unica via resta "Reset RetroArch settings" dai Tools; i Tools
  restano in Home.

## Checklist per la prova sul dispositivo

- [ ] All'accensione si apre Home, i sistemi mostrati sono solo quelli con giochi
- [ ] Un gioco parte, FN apre il menu, Continue lo riprende
- [ ] Save nello slot 1, Load dallo slot 1, l'anteprima corrisponde
- [ ] Quit game torna a Home, il gioco è in cima a Recenti
- [ ] Riaprire il gioco da Recenti riprende dal punto lasciato
- [ ] Sleep/Power off durante il gioco, poi riaccensione: il gioco riprende
- [ ] Advanced apre RGUI; uscendo si torna a Home
- [ ] Volume, luminosità, profilo come prima; zram attiva
