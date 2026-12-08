// SPDX-License-Identifier: GPL-3.0-or-later
// Pegasus's own settings in the pocket look (the layout of GamesView: the
// panel with the selected line, the well with five rows). Opened by
// rootfs/pegasus/MenuLayer.qml over any theme.
//
// Only what does something on the console is here. Left out: language and
// full screen (nothing to change), mouse, buttons and gamepad layout
// (sdl_controllers.txt), game folders (aArkOS's metadata), hiding after a
// launch (pegasus-launch stops Pegasus), the PC stores among the sources.
import QtQuick 2.8
import QtMultimedia 5.9
import "Colors.js" as C
import "Files.js" as Files
import "look.js" as Look

FocusScope {
    id: menu

    signal close()

    width: 640
    height: 480
    focus: true

    property string page: "main"
    property int sel: 0
    property int firstRow: 0
    // the game list no longer matches the settings: read again on the way out
    property bool stale: false
    property bool sounds: false
    property string clock

    readonly property int rows: 5
    readonly property var settings: Internal.settings
    readonly property var lines: page === "main" ? mainLines() : sourceLines()
    readonly property var line: lines[Math.min(sel, lines.length - 1)]

    function open() {
        page = "main";
        sel = 0;
        firstRow = 0;
        stale = false;
        clock = Qt.formatTime(new Date(), "hh:mm");
        Files.read("/var/lib/r36s/settings", function (t) {
            var s = Files.parseSettings(t);
            sounds = s.menu_sounds !== "0" && s.menu_sounds !== "off";
        });
    }

    // a line: {title, value, about (lines of the panel), act(dir)}; only a
    // line with a value answers left and right
    function onOff(v) { return v ? "On" : "Off"; }
    function mainLines() {
        var s = settings;
        return [
            { title: "Theme", value: s.themes.currentName,
              about: ["The look of the home screen.", "This menu opens with START in every theme."],
              act: function (dir) {
                  var n = s.themes.rowCount();
                  s.themes.currentIndex = (s.themes.currentIndex + dir + n) % n;
              } },
            { title: "Scan at start", value: onOff(s.scanOnLaunch),
              about: ["Look for games at every start. Off starts", "faster, but new games need Reload games."],
              act: function () { s.scanOnLaunch = !s.scanOnLaunch; } },
            { title: "Check game files", value: onOff(s.verifyFiles),
              about: ["List only games whose file is there.", "Off makes the scan faster."],
              act: function () { s.verifyFiles = !s.verifyFiles; stale = true; } },
            { title: "Show missing games", value: onOff(s.showMissingGames),
              about: ["List games whose file is gone too.", "Needs Check game files."],
              act: function () { s.showMissingGames = !s.showMissingGames; stale = true; } },
            { title: "Data sources", value: "",
              about: ["Where games and their pictures", "are looked for."],
              act: function () { go("sources"); } },
            { title: "Reload games", value: "",
              about: ["Look for new games now."],
              act: function () { stale = true; leave(); } }
        ];
    }
    function sourceLines() {
        var out = [];
        for (var i = 0; i < sources.count; i++) {
            var it = sources.itemAt(i);
            if (it && ["Steam", "GOG", "Lutris"].indexOf(it.name) < 0)
                out.push({ title: it.name, value: onOff(it.on), about: ["A source of games or pictures."], act: it.toggle });
        }
        return out;
    }
    // Pegasus's list of sources has no get(): one item for each
    Repeater {
        id: sources
        model: Internal.settings.providers
        delegate: Item {
            readonly property string name: model.name
            readonly property bool on: model.enabled
            function toggle() { model.enabled = !model.enabled; menu.stale = true; }
        }
    }

    function go(to) {
        page = to;
        sel = to === "main" ? 4 : 0;
        firstRow = 0;
    }
    function leave() {
        var reload = stale;
        stale = false;
        close();
        if (reload)
            settings.reloadProviders();
    }
    function move(to) {
        if (to < 0 || to >= lines.length)
            return;
        sel = to;
        firstRow = Math.max(sel - rows + 1, Math.min(firstRow, sel));
        play(sMove);
    }

    SoundEffect { id: sMove; source: "assets/move.wav" }
    SoundEffect { id: sSelect; source: "assets/select.wav" }
    SoundEffect { id: sChange; source: "assets/change.wav" }
    SoundEffect { id: sBack; source: "assets/back.wav" }
    function play(s) {
        if (sounds)
            s.play();
    }

    Keys.onPressed: {
        event.accepted = true;
        if (event.key === Qt.Key_Up) { move(sel - 1); return; }
        if (event.key === Qt.Key_Down) { move(sel + 1); return; }
        if (event.isAutoRepeat)
            return;
        var side = event.key === Qt.Key_Left ? -1 : event.key === Qt.Key_Right ? 1 : 0;
        if (api.keys.isAccept(event) || (side !== 0 && line.value !== "")) {
            play(line.value !== "" ? sChange : sSelect);
            line.act(side || 1);
        } else if (api.keys.isCancel(event) && page !== "main") {
            play(sBack);
            go("main");
        } else if (api.keys.isCancel(event) || api.keys.isMenu(event)) {
            play(sBack);
            leave();
        }
    }
    Keys.onReleased: event.accepted = true

    // --- drawing ---------------------------------------------------------------
    FontLoader { source: "assets/fonts/aarkos-pixel-regular.ttf" }
    FontLoader { source: "assets/fonts/aarkos-pixel-bold.ttf" }
    FontLoader { source: "assets/fonts/aarkos-pixel-small.ttf" }

    Image { anchors.fill: parent; source: "assets/background.png"; smooth: false }
    StatusBar {
        title: menu.page === "main" ? "Pegasus" : "Data sources"
        clock: menu.clock
        battery: isNaN(api.device.batteryPercent) ? -1 : Math.round(api.device.batteryPercent * 100)
        charging: api.device.batteryCharging
    }

    // the panel: the selected line
    Image { x: 16; y: 34; source: "assets/panel98-" + Look.tools[1] + ".png"; smooth: false }
    Image { x: 36; y: 52; source: "assets/icontile-list.png"; smooth: false }
    Image { x: 46; y: 62; source: "assets/icons/settings.png"; smooth: false }
    PText { x: 124; y: 54; face: "small"; color: C.LAVENDER; text: "PEGASUS" }
    PText { x: 124; y: 72; face: "bold"; color: C.PEACH; shadowed: true; text: menu.line ? menu.line.title : ""; maxWidth: 240 }
    PText { x: 124; y: 98; color: C.GOLD; shadowed: true; text: menu.line ? menu.line.value : ""; maxWidth: 240 }
    Column {
        x: 36
        y: 134
        spacing: 6
        Repeater {
            model: menu.line ? menu.line.about : []
            delegate: PText { text: modelData; shadowed: true; maxWidth: 284 }
        }
    }
    PText {
        x: 36; y: 196
        face: "small"; color: C.LAVENDER
        text: Internal.meta.gitRevision + " " + Internal.meta.gitDate
        maxWidth: 284
    }

    // the list
    Image { x: 16; y: 242; source: "assets/well.png"; smooth: false }
    readonly property bool bar: lines.length > rows
    readonly property int rw: bar ? 286 : 296
    Repeater {
        model: Math.min(menu.rows, menu.lines.length - menu.firstRow)
        delegate: Item {
            readonly property var l: menu.lines[menu.firstRow + index]
            readonly property bool selected: menu.firstRow + index === menu.sel
            x: 24
            y: 2 * (126 + index * 17)
            Image { visible: parent.selected; source: "assets/row-" + menu.rw + ".png"; smooth: false }
            PText {
                x: 14; y: 6
                face: parent.selected ? "bold" : "regular"
                color: parent.selected ? C.NIGHT : C.SNOW
                shadowed: !parent.selected
                text: parent.l ? parent.l.title : ""
                maxWidth: 170
            }
            PText {
                x: 2 * (menu.rw - 7 - logicalWidth); y: 6
                color: parent.selected ? C.INDIGO : C.LAVENDER
                text: parent.l ? parent.l.value : ""
                maxWidth: 90
            }
        }
    }
    Item {
        visible: menu.bar
        Image { x: 602; y: 254; source: "assets/vtrack.png"; smooth: false }
        readonly property int th: Math.max(Math.floor(84 * menu.rows / Math.max(menu.lines.length, 1)), 8)
        BorderImage {
            x: 602
            y: 2 * (127 + Math.floor((84 - parent.th) * menu.firstRow / Math.max(menu.lines.length - menu.rows, 1)))
            width: 10
            height: 2 * parent.th
            source: "assets/vthumb.png"
            border { left: 0; right: 0; top: 4; bottom: 4 }
            smooth: false
        }
    }
    Hints {
        items: [{ key: "B", label: "Back", side: "left" },
                { key: "A", label: menu.line && menu.line.value !== "" ? "Change" : "Open", side: "right" }]
    }
}
