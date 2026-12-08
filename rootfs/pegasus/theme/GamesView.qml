// SPDX-License-Identifier: GPL-3.0-or-later
// The games of a place (page.rs list with info_h 98, Home's game list):
// the panel with the selected game, the well with five rows, the scroll
// bar. Logical coordinates (320x240) times 2.
import QtQuick 2.8
import "Colors.js" as C

Item {
    id: view

    // the place: {title, icon, accent}; the games: Pegasus Game objects
    property var place: null
    property var games: []
    property int sel: 0
    property int firstRow: 0

    readonly property int rows: 5
    readonly property var game: games.length > 0 ? games[Math.min(sel, games.length - 1)] : null
    readonly property string boxArt: game ? game.assets.boxFront : ""
    readonly property string file: game && game.files.count > 0 ? game.files.get(0).path : ""

    width: 640
    height: 480

    // --- the panel (8,17, 304x98), page.rs page_info ---------------------------
    Image {
        x: 16
        y: 34
        source: view.place ? "assets/panel98-" + view.place.accent + ".png" : ""
        smooth: false
    }
    // box art (64x64 at 18,26) or the system's icon on a tile (34x34 at 18,26)
    Item {
        visible: view.boxArt !== ""
        Rectangle { x: 34; y: 54; width: 132; height: 132; color: C.SHADOW }
        Rectangle { x: 34; y: 50; width: 132; height: 132; color: C.SNOW }
        Image {
            x: 36; y: 52; width: 128; height: 128
            source: view.boxArt
            fillMode: Image.Stretch
            asynchronous: true
            sourceSize { width: 128; height: 128 }
        }
    }
    Item {
        visible: view.boxArt === "" && view.game !== null
        Image { x: 36; y: 52; source: "assets/icontile-list.png"; smooth: false }
        Image { x: 46; y: 62; source: view.place ? "assets/icons/" + view.place.icon + ".png" : ""; smooth: false }
    }
    readonly property int tx: boxArt !== "" ? 94 : 62
    PText { x: 2 * view.tx; y: 54; face: "small"; color: C.LAVENDER; text: view.place ? view.place.title : "" }
    PText {
        x: 2 * view.tx; y: 72
        face: "bold"; color: C.PEACH; shadowed: true
        text: view.game ? view.game.title : ""
        maxWidth: 302 - view.tx
    }
    PText {
        x: 2 * view.tx; y: 98
        color: C.GOLD; shadowed: true
        text: view.game && view.game.favorite ? "Favourite" : ""
    }
    // details: who made it, the year
    Column {
        x: 2 * view.tx
        y: 126
        spacing: 6
        Repeater {
            model: view.game ? [view.game.developer, view.game.releaseYear > 0 ? "" + view.game.releaseYear : ""]
                                .filter(function (d) { return d !== ""; }) : []
            delegate: PText { text: modelData; shadowed: true; maxWidth: 302 - view.tx }
        }
    }
    // the file name at the bottom of the panel (17 + 98 - 17)
    PText {
        x: 36; y: 196
        face: "small"; color: C.LAVENDER
        text: view.file.substring(view.file.lastIndexOf("/") + 1)
        maxWidth: 284
    }

    // --- the list (well at 8,121, 304x96) --------------------------------------
    Image { x: 16; y: 242; source: "assets/well.png"; smooth: false }
    readonly property bool bar: games.length > rows
    readonly property int rw: bar ? 286 : 296
    Repeater {
        model: Math.min(view.rows, Math.max(0, view.games.length - view.firstRow))
        delegate: Item {
            readonly property int k: view.firstRow + index
            readonly property bool selected: k === view.sel
            readonly property var g: view.games[k]
            x: 24
            y: 2 * (126 + index * 17)
            Image { visible: parent.selected; source: "assets/row-" + view.rw + ".png"; smooth: false }
            PText {
                x: 14; y: 6
                face: parent.selected ? "bold" : "regular"
                color: parent.selected ? C.NIGHT : C.SNOW
                shadowed: !parent.selected
                text: parent.g ? parent.g.title : ""
                maxWidth: view.rw - 14 - 10
            }
            // a favourite: a dot at the right (Value::Mark)
            Rectangle {
                visible: parent.g ? parent.g.favorite : false
                x: 2 * (view.rw - 7 - 3); y: 12; width: 6; height: 6
                color: parent.selected ? C.INDIGO : C.LAVENDER
            }
        }
    }
    // the scroll bar (parts::vscroll at 301,127, 84 high)
    Item {
        visible: view.bar
        Image { x: 602; y: 254; source: "assets/vtrack.png"; smooth: false }
        readonly property int th: Math.max(Math.floor(84 * view.rows / Math.max(view.games.length, 1)), 8)
        BorderImage {
            x: 602
            y: 2 * (127 + Math.floor((84 - parent.th) * view.firstRow / Math.max(view.games.length - view.rows, 1)))
            width: 10
            height: 2 * parent.th
            source: "assets/vthumb.png"
            border { left: 0; right: 0; top: 4; bottom: 4 }
            smooth: false
        }
    }
}
