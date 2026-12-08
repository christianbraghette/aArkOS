// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Christian Braghette
// aArkOS theme for Pegasus Frontend: Home's screens in the pocket look
// (rootfs/pegasus/README.md).
//
//   places   the carousel (SystemsView): Recently played, the systems with
//            games in the order of systems.list, Favourites, Settings
//   games    the list of a place (GamesView)
//
// START on the places opens Pegasus's own settings (PegasusMenu.qml);
// every other button is taken here. The
// system menu stays on FN (r36s-sysmenu). "Settings" asks the system menu
// to open its Settings over this screen (C7). A game is launched by
// Pegasus, through pegasus-launch (C2).
//
// Power: nothing moves; the scene changes on a button press and when the
// clock's minute changes (as Home).
import QtQuick 2.8
import QtMultimedia 5.9
import "Colors.js" as C
import "Files.js" as Files
import "look.js" as Look

FocusScope {
    id: root

    width: 640
    height: 480

    readonly property string settingsFile: "/var/lib/r36s/settings"
    readonly property string recentsFile: "/root/.config/aarkos/recents"
    readonly property string sysmenuFifo: "/run/r36s/sysmenu.cmd"
    readonly property string readyFile: "/run/r36s/pegasus.ready"

    // --- fonts: nothing is drawn before they are loaded (widths) ---------------
    FontLoader { id: fRegular; source: "assets/fonts/aarkos-pixel-regular.ttf" }
    FontLoader { id: fBold; source: "assets/fonts/aarkos-pixel-bold.ttf" }
    FontLoader { id: fSmall; source: "assets/fonts/aarkos-pixel-small.ttf" }
    readonly property bool fontsReady: fRegular.status === FontLoader.Ready
        && fBold.status === FontLoader.Ready && fSmall.status === FontLoader.Ready

    // --- state ---------------------------------------------------------------------
    property var places: []
    property int placeSel: 0
    property string screen: "places"
    property var games: []
    property int gameSel: 0
    property int gameTop: 0
    property var recents: []          // rom paths, the most recent first
    property var byPath: ({})         // rom path -> {game, place}
    property bool sounds: true
    property string clock: Qt.formatTime(new Date(), "hh:mm")

    // --- the system's look of a place ----------------------------------------------
    function shortName(name) {
        var i = name.indexOf(" - ");
        var s = i >= 0 ? name.substring(i + 3) : name;
        var shorter = {
            "Super Nintendo Entertainment System": "Super Nintendo",
            "Nintendo Entertainment System": "NES",
            "Family Computer Disk System": "Famicom Disk System",
            "Master System - Mark III": "Master System"
        };
        return shorter[s] || s;
    }
    function maker(name) {
        var i = name.indexOf(" - ");
        return i >= 0 ? name.substring(0, i).toUpperCase() : "";
    }
    function extra(c, key) {
        var v = c.extra[key];
        return Array.isArray(v) ? v[0] : (v === undefined ? "" : "" + v);
    }
    function count(n) {
        return n === 1 ? "1 game" : n + " games";
    }
    function modelArray(model) {
        var out = [];
        for (var i = 0; i < model.count; i++)
            out.push(model.get(i));
        return out;
    }

    // Recently played, the systems, Favourites, Settings (Home: Main list)
    function buildPlaces() {
        var systems = [];
        var map = {};
        for (var i = 0; i < api.collections.count; i++) {
            var c = api.collections.get(i);
            var games = modelArray(c.games);
            if (games.length === 0)
                continue;
            var folder = extra(c, "folder");
            var look = Look.systems[folder] || Look.other;
            var p = {
                kind: "system", key: folder, title: shortName(c.name), kicker: maker(c.name),
                line: count(games.length), sub: count(games.length).toUpperCase(),
                icon: look[0], accent: look[1], games: games,
                order: parseInt(extra(c, "order")) || 999
            };
            systems.push(p);
            games.forEach(function (g) {
                if (g.files.count > 0)
                    map[g.files.get(0).path] = { game: g, place: p };
            });
        }
        systems.sort(function (a, b) { return a.order - b.order; });
        byPath = map;

        var out = [];
        var recent = recents.map(function (r) { return map[r]; }).filter(function (e) { return e !== undefined; });
        if (recent.length > 0)
            out.push({
                kind: "recent", key: "recent", title: "Recently played", kicker: "YOUR GAMES",
                line: count(recent.length), sub: count(recent.length).toUpperCase(),
                icon: Look.recent[0], accent: Look.recent[1],
                games: recent.map(function (e) { return e.game; })
            });
        out = out.concat(systems);
        var favs = [];
        systems.forEach(function (s) {
            s.games.forEach(function (g) { if (g.favorite) favs.push(g); });
        });
        if (favs.length > 0)
            out.push({
                kind: "favourites", key: "favourites", title: "Favourites", kicker: "YOUR GAMES",
                line: count(favs.length), sub: count(favs.length).toUpperCase(),
                icon: Look.favourites[0], accent: Look.favourites[1], games: favs
            });
        out.push({
            kind: "settings", key: "settings", title: "Settings", kicker: "AARKOS",
            line: "Display, sound, network, system", sub: "SYSTEM MENU",
            icon: "settings", accent: Look.tools[1], games: []
        });
        places = out;
    }

    // the places again (Favourites came or went), on the same place
    property bool favouritesChanged: false
    function rebuildPlaces() {
        var key = places.length > 0 ? places[placeSel].key : "";
        buildPlaces();
        placeSel = 0;
        for (var i = 0; i < places.length; i++)
            if (places[i].key === key)
                placeSel = i;
        favouritesChanged = false;
    }

    // the last game played (on the place, or anywhere): the panel's card;
    // without any game, where they go
    function lastCard(place) {
        if (Object.keys(byPath).length === 0)
            return { label: "NO GAMES YET", title: "Copy them to EASYROMS, then restart", right: "", image: "" };
        for (var i = 0; i < recents.length; i++) {
            var e = byPath[recents[i]];
            if (!e)
                continue;
            if (place && place.kind === "system" && e.place !== place)
                continue;
            if (place && place.kind === "settings")
                return null;
            return { label: "LAST PLAYED", title: e.game.title, right: e.place.title, image: e.game.assets.boxFront || "" };
        }
        return null;
    }

    // --- sounds (ui::pocket::sound, played only if menu_sounds is on) ----------------
    SoundEffect { id: sMove; source: "assets/move.wav" }
    SoundEffect { id: sSelect; source: "assets/select.wav" }
    SoundEffect { id: sBack; source: "assets/back.wav" }
    SoundEffect { id: sChange; source: "assets/change.wav" }
    SoundEffect { id: sError; source: "assets/error.wav" }
    SoundEffect { id: sLaunch; source: "assets/launch.wav" }
    function play(s) {
        if (sounds)
            s.play();
    }

    // the settings again (the system menu may have changed menu_sounds), at
    // most every few seconds, on a button press
    property double settingsRead: 0
    function readSettings() {
        if (Date.now() - settingsRead < 3000)
            return;
        settingsRead = Date.now();
        Files.read(settingsFile, function (t) {
            var s = Files.parseSettings(t);
            sounds = s.menu_sounds !== "0" && s.menu_sounds !== "off";
        });
    }

    // --- moving ----------------------------------------------------------------------
    function save() {
        api.memory.set("place", places.length > 0 ? places[placeSel].key : "");
        api.memory.set("screen", screen);
        api.memory.set("gameSel", gameSel);
        api.memory.set("gameTop", gameTop);
    }
    function openPlace() {
        var p = places[placeSel];
        if (p.kind === "settings") {
            // asked for when A is released (Keys.onReleased): the system
            // menu takes the gamepad as it opens, and a release Pegasus
            // never saw would leave A held for SDL, so that the next press
            // of A was lost
            play(sSelect);
            settingsOnRelease = true;
            return;
        }
        play(sSelect);
        games = p.games;
        gameSel = 0;
        gameTop = 0;
        screen = "games";
        save();
    }
    function moveGame(to) {
        var n = games.length;
        if (n === 0)
            return;
        to = Math.max(0, Math.min(n - 1, to));
        if (to === gameSel)
            return;
        gameSel = to;
        if (gameSel < gameTop)
            gameTop = gameSel;
        if (gameSel >= gameTop + 5)
            gameTop = gameSel - 4;
        play(sMove);
    }
    // L2 / R2: the first game of the previous / next letter (Home's "Letter")
    function letter(dir) {
        var first = function (i) { return (games[i].title || "").charAt(0).toUpperCase(); };
        var cur = first(gameSel), i = gameSel;
        if (dir > 0) {
            while (i < games.length - 1 && first(i) === cur)
                i++;
        } else {
            while (i > 0 && first(i - 1) === cur)
                i--;
            if (i === gameSel && i > 0) {
                var prev = first(i - 1);
                while (i > 0 && first(i - 1) === prev)
                    i--;
            }
        }
        moveGame(i);
    }
    function launch(g) {
        if (!g)
            return;
        play(sLaunch);
        save();
        pending = g;
        launchTimer.start();
    }
    // the launch sound first, then Pegasus runs pegasus-launch (which stops it)
    property var pending: null
    Timer { id: launchTimer; interval: 250; onTriggered: { if (root.pending) root.pending.launch(); root.pending = null; } }

    property bool settingsOnRelease: false
    Keys.onReleased: {
        event.accepted = true;
        if (settingsOnRelease && !event.isAutoRepeat && api.keys.isAccept(event)) {
            settingsOnRelease = false;
            Files.write(sysmenuFifo, "settings\n");
        }
    }

    Keys.onPressed: {
        // left to Pegasus (main.qml), which opens its menu
        if (screen === "places" && api.keys.isMenu(event) && !event.isAutoRepeat) {
            readSettings();
            play(sSelect);
            return;
        }
        event.accepted = true;
        if (event.isAutoRepeat && !(event.key === Qt.Key_Up || event.key === Qt.Key_Down
                                    || event.key === Qt.Key_Left || event.key === Qt.Key_Right))
            return;
        readSettings();
        if (screen === "places") {
            if (event.key === Qt.Key_Left || api.keys.isPrevPage(event)) {
                if (placeSel > 0) { placeSel--; play(sMove); save(); }
            } else if (event.key === Qt.Key_Right || api.keys.isNextPage(event)) {
                if (placeSel + 1 < places.length) { placeSel++; play(sMove); save(); }
            } else if (api.keys.isAccept(event)) {
                openPlace();
            } else if (api.keys.isDetails(event)) {
                // X: Resume, the last game played (Home's hint)
                var e = recents.length > 0 ? byPath[recents[0]] : undefined;
                if (e) launch(e.game); else play(sError);
            }
        } else {
            if (event.key === Qt.Key_Up) moveGame(gameSel - 1);
            else if (event.key === Qt.Key_Down) moveGame(gameSel + 1);
            else if (event.key === Qt.Key_Left) moveGame(gameSel - 5);
            else if (event.key === Qt.Key_Right) moveGame(gameSel + 5);
            else if (api.keys.isPageUp(event)) letter(-1);
            else if (api.keys.isPageDown(event)) letter(1);
            else if (api.keys.isAccept(event)) launch(games[gameSel]);
            else if (api.keys.isCancel(event)) {
                play(sBack);
                screen = "places";
                if (favouritesChanged)
                    rebuildPlaces();
                save();
            }
            else if (api.keys.isFilters(event)) {
                // Y: favourite or not
                var g = games[gameSel];
                if (g) { g.favorite = !g.favorite; favouritesChanged = true; play(sChange); }
            }
        }
    }

    // --- the clock: once a minute, on the minute ----------------------------------------
    Timer {
        id: clockTimer
        repeat: false
        onTriggered: {
            root.clock = Qt.formatTime(new Date(), "hh:mm");
            interval = 60000 - (new Date().getSeconds() * 1000 + new Date().getMilliseconds()) + 50;
            start();
        }
    }

    // --- start ------------------------------------------------------------------------------
    Component.onCompleted: {
        Files.read(settingsFile, function (t) {
            var s = Files.parseSettings(t);
            sounds = s.menu_sounds !== "0" && s.menu_sounds !== "off";
        });
        settingsRead = Date.now();
        Files.read(recentsFile, function (t) {
            recents = Files.parseRecents(t);
            buildPlaces();
            // where we were (Pegasus keeps api.memory on disk: it lasts across
            // games, after which the frontend starts Pegasus again)
            var key = api.memory.get("place");
            for (var i = 0; i < places.length; i++)
                if (places[i].key === key)
                    placeSel = i;
            if (api.memory.get("screen") === "games" && places.length > 0 && places[placeSel].games.length > 0) {
                games = places[placeSel].games;
                gameSel = Math.min(api.memory.get("gameSel") || 0, games.length - 1);
                gameTop = Math.min(api.memory.get("gameTop") || 0, gameSel);
                if (gameSel >= gameTop + 5)
                    gameTop = gameSel - 4;
                screen = "games";
            }
            clockTimer.interval = 60000 - (new Date().getSeconds() * 1000 + new Date().getMilliseconds()) + 50;
            clockTimer.start();
            readyTimer.start();
        });
    }
    // the first screen is drawn: tell /usr/libexec/r36s/pegasus (its log line)
    Timer { id: readyTimer; interval: 1; onTriggered: Files.write(root.readyFile, "ready\n") }

    // --- drawing ------------------------------------------------------------------------------
    Image { anchors.fill: parent; source: "assets/background.png"; smooth: false }

    Loader {
        anchors.fill: parent
        active: root.fontsReady
        sourceComponent: Item {
            StatusBar {
                title: root.screen === "games" && root.places.length > 0 ? root.places[root.placeSel].title : "aArkOS"
                clock: root.clock
                battery: isNaN(api.device.batteryPercent) ? -1 : Math.round(api.device.batteryPercent * 100)
                charging: api.device.batteryCharging
            }
            SystemsView {
                visible: root.screen === "places"
                places: root.places
                sel: root.placeSel
                card: root.places.length > 0 ? root.lastCard(root.places[root.placeSel]) : null
            }
            GamesView {
                visible: root.screen === "games"
                place: root.places.length > 0 ? root.places[root.placeSel] : null
                games: root.games
                sel: root.gameSel
                firstRow: root.gameTop
            }
            Hints {
                items: root.screen === "places"
                    ? (root.recents.length > 0 ? [{ key: "X", label: "Resume", side: "left" }] : [])
                        .concat([{ key: "FN", label: "Menu", side: "centre" },
                                 { key: "START", label: "Pegasus", side: "centre" },
                                 { key: "A", label: "Open", side: "right" }])
                    : [{ key: "B", label: "Back", side: "left" },
                       { key: "Y", label: "Favourite", side: "centre" },
                       { key: "A", label: "Play", side: "right" }]
            }
        }
    }
}
