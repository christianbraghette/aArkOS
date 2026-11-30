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
niente codice di retrocompatibilità o migrazione (build alpha); binari
statici. **Linguaggio (decisione dell'utente, 2026-11-25): la UI è in Rust**,
cargo workspace in `src/` (crate `ui` libreria, binari `home` e `sysmenu`),
target `aarch64-unknown-linux-musl`, binari statici, `unsafe` solo per
ioctl/mmap ben delimitati. Restano in C i pezzi piccoli e stabili:
`r36s-input` (anche nel firmware), il core `aarkos_launcher`
(da togliere).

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

**C1. Crate `ui`** (`src/ui/`, FATTO in Fase 0; leggere `src/ui/src/lib.rs`
e i moduli, che sono documentati). API pubblica:

- `draw::Canvas { w, h, px: Vec<u32> }` XRGB8888: `new`, `clear`, `fill`,
  `rrect`, `text`/`text_right`/`text_centre` (con `&mut Font`),
  `Canvas::dimmed`, `write_ppm` (preview); `draw::blend`.
- `font::Font`: `Font::open(REGULAR|BOLD, px)` o `Font::new(&bytes, px)`,
  `width`, `height`, `ascent`; file da `/usr/share/aarkos/fonts`
  (`AARKOS_FONTS` per il preview su PC).
- `palette`: `PANEL`, `BORDER`, `RULE`, `TEXT`, `DIM`, `TITLE`, `ACCENT`,
  `SEL`, `TRACK`, `WARN`, `BAD` (colori aArkOS).
- `input::Input`: `open()`, `next(timeout_ms) -> Event::{Press(code), FnUp,
  Timeout, Gone}`, `fn_held`, `fn_used`, `grab`, `wait_released`; costanti
  `BTN_A/B/X/Y/L1/R1/L2/R2/SELECT/START/FN/UP/DOWN/LEFT/RIGHT`,
  `KEY_VOLUMEUP/DOWN`. Repeat su d-pad e volume.
- `kms::Output` (DRM master, per Home): `open()`, `w`, `h`,
  `present(&Canvas)` con page flip. `kms::Borrowed` (per sysmenu): `open()`,
  `read() -> Canvas`, `write(&Canvas)`.
- `status`: `battery() -> Option<Battery{percent, charging}>`, `clock()`,
  `timestamp()`, `line()`.
- `settings`: `list() -> Values{volume, brightness, profile}`, `step`, `set`,
  `PROFILES`. `log::log(stage, msg)`: syslog + `BOOT:/logs/boot.log`.
  `bmp::write`.
- Le immagini PNG (anteprime degli stati, copertine) non ci sono ancora: chi
  ne ha bisogno lo chiede, e verranno aggiunte in `ui` con il crate `png`.

Build: `build.sh` (funzione `build_rust`) installa rustup per root se manca,
poi la stable con il target musl e compila `src/` con `cargo --locked`
(link statico via `aarch64-linux-gnu-gcc`, `src/.cargo/config.toml`; cargo va
lanciato DA `src/`). Dipendenze: solo crate diffusi con licenza compatibile
con GPLv3 (MIT/Apache/Zlib); `Cargo.lock` nel repo.

**C2. Home ↔ frontend** (`/run/r36s/launch`, una riga, poi Home esce con 0):

- `game<TAB><core><TAB><percorso rom>`: il frontend avvia
  `run-core <core> <rom>` e al ritorno riavvia Home.
- `program<TAB><percorso>[<TAB><argomento>...]`: il programma di un plugin
  (permesso `run`), solo un file dentro `/roms/plugins/<nome>/` (il
  frontend lo ricontrolla sul percorso reale); gira nella sua cartella con
  il display ceduto come per un gioco, poi Home riparte.
- `retroarch`: RetroArch senza gioco con il menu visibile ("Impostazioni
  avanzate" da Home).
- File assente all'uscita = Home riavviata (crash): il frontend la riavvia,
  con la stessa protezione "riparte troppo in fretta" di oggi.
- Stato persistente di Home: `/root/.config/aarkos/home.state` (posizione,
  sistema aperto) e `/root/.config/aarkos/recents` (una riga per gioco,
  `<core><TAB><rom>`, il più recente in cima, massimo 20). Recenti li scrive
  il frontend prima di avviare un gioco: un solo scrittore.

**C3. Menu di sistema ↔ RetroArch** (FIFO `/run/r36s/retroarch.cmd`, stdin
di RetroArch 1.22.2). FISSATO dalle note di Fase 0:
[docs/retroarch-notes.md](retroarch-notes.md), sezione "Recommendations",
che è parte del contratto. In breve:

- I comandi stdin valgono come la pressione di un tasto per un frame: tutto
  ciò che arriva durante il SIGSTOP viene letto in una volta sola alla
  ripresa, e i duplicati si fondono in uno. Quindi i comandi si mandano DOPO
  SIGCONT, uno per riga, a ~100 ms l'uno dall'altro quando si ripetono.
- Carica slot n: `LOAD_STATE_SLOT n` (assoluto).
- Salva in slot n: non esiste `SAVE_STATE_SLOT` in 1.22.2. Il menu tiene lo
  slot corrente `cur` (0 a ogni avvio di gioco), manda `|n-cur|` righe
  `STATE_SLOT_PLUS`/`MINUS` (mai sotto 0) e poi `SAVE_STATE`; `cur = n`.
  Slot offerti: 0..3 più "Resume" (lo stato automatico).
- Anteprime: `<rom>.state.png`, `<rom>.stateN.png`, `<rom>.state.auto.png`
  accanto alla ROM (con `sort_savestates_enable = "false"`).
- Esci dal gioco: `QUIT` (salvataggio automatico sincrono, poi RetroArch
  esce e il frontend torna a Home). Mai `SAVE_STATE` nella stessa scrittura.
  Sostituisce `CLOSE_CONTENT`.
- Impostazioni avanzate: `MENU_TOGGLE` (funziona anche con tutti i tasti del
  menu disattivati).
- Power off / Restart / Sleep durante un gioco: `QUIT`, attesa che RetroArch
  esca (timeout 10 s), poi l'azione. Al risveglio/riaccensione Home offre
  "Resume" in Recenti.

**C4. Configurazione RetroArch** (`rootfs/retroarch.cfg`): il blocco "C4" di
[docs/retroarch-notes.md](retroarch-notes.md) (`quit_press_twice = "false"`,
`quit_on_close_content = "1"`, salvataggi automatici, anteprime, niente
sottocartelle per core, nessun tasto apre il menu, hotkey degli slot
disattivate perché lo slot lo gestisce il menu di sistema). SELECT+R1/L1
(salva/carica nello slot corrente) e SELECT+R2 (avanti veloce) restano.

**Bug già presente** (build attuale, non ancora provato sul dispositivo):
"Quit game" manda un solo `CLOSE_CONTENT`, che con `quit_press_twice` di
default (true) mostra solo "premi di nuovo". Lo correggono B (`QUIT`) e C
(`quit_press_twice = "false"`).

## Fasi e lavoro in parallelo

### Fase 0: fondamenta (sequenziale, sessione principale)

1. `git init` locale del progetto più un commit iniziale (nessun remote). Serve
   perché ogni agente lavori in un proprio worktree e per poter confrontare e
   unire. Si esclude `out/`.
2. Lettura dell'handover di `aarkos-3f`: cosa è verificato, cosa no, stato
   della build.
3. FATTO: workspace Rust in `src/` (`ui`, `sysmenu`, scheletro `home`),
   `r36s-sysmenu` portato in Rust con la palette aArkOS, build.sh aggiornato,
   harness in `tests/qemu/` (tutti i controlli PASS); rimossi
   `r36s-sysmenu.c` e `tools/make-font.py`.
4. FATTO (`docs/retroarch-notes.md`, RetroArch 1.22.2 letto dal sorgente).
   Ricerca su RetroArch 1.22 (agente di sola lettura, in parallelo ai punti
   1-3): elenco esatto dei comandi stdin, nomi dei file stato/anteprima,
   opzioni per nascondere il menu, comportamento di `QUIT` con
   `savestate_auto_save`, nomi esatti di `input_close_content_btn` /
   `input_exit_emulator_btn`. Risultato in `docs/retroarch-notes.md`.
   Completa C3 e C4.

### Fase 1: quattro agenti in parallelo (worktree separati, file disgiunti)

| Agente | Possiede | Compito |
|---|---|---|
| **A: Home** | `src/home/` (crate già nella workspace, scheletro) | `aarkos-home`: `kms::Output`, liste (Recenti, sistemi da `systems.list` con giochi presenti, giochi con filtro estensioni), navigazione stile MinUI (L1/R1 pagina, lettera iniziale), Tools, "Advanced (RetroArch)"; scrive C2; `--preview <ppm>` per schermate di test |
| **B: Menu in gioco** | `src/sysmenu/` | sezione gioco: Continue, Save, Load con slot e anteprima PNG, Quit game via `QUIT`, Advanced via `MENU_TOGGLE`; salvataggio prima di Sleep/Power off/Restart (C3) |
| **C: Integrazione** | `rootfs/frontend`, `rootfs/retroarch.cfg`, `rootfs/run-core`, `build.sh`, `src/launcher/`, `rootfs/make-playlists` | ciclo frontend Home → gioco → Home (C2), scrittura di Recenti, configurazione RetroArch (C4), compilazione e installazione di Home, rimozione del core `aarkos_launcher` e di `make-playlists` se non servono più, README della partizione BOOT |
| **D: Test** | `tests/` | l'harness esiste già (`tests/qemu/run.sh` + `init-sysmenu`, PASS/FAIL e frame PNG): aggiungere una "RetroArch finta" (processo chiamato `retroarch` che mappa un finto `/usr/lib/libretro/x_libretro.so`, legge la FIFO e registra i comandi), scenari per salva/carica/quit, per Home (avvio, navigazione, scrittura di `/run/r36s/launch`) e per il ciclo frontend |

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
