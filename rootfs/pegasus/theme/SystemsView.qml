// SPDX-License-Identifier: GPL-3.0-or-later
// Home's first screen (page.rs carousel): the information panel tinted by
// the selected place, its neighbours' names by L and R, the name bubble,
// the carousel of tiles and its scroll bar. Logical coordinates (320x240)
// times 2.
import QtQuick 2.8
import "Colors.js" as C

Item {
    id: view

    // [{title, kicker, line, sub, icon, accent}]
    property var places: []
    property int sel: 0
    // the last game played, or where games go: {label, title, right, image}
    // or null
    property var card: null

    width: 640
    height: 480

    Metrics { id: m }

    readonly property var cur: places.length > 0 ? places[Math.min(sel, places.length - 1)] : null

    // --- the information panel (8,17, 304x84), page.rs home_info -----------
    Image {
        x: 16
        y: 34
        source: view.cur ? "assets/panel84-" + view.cur.accent + ".png" : ""
        smooth: false
    }
    Image { x: 36; y: 50; source: "assets/icontile-home.png"; smooth: false; visible: view.cur !== null }
    Image {
        x: 48
        y: 60
        source: view.cur ? "assets/icons/" + view.cur.icon + ".png" : ""
        smooth: false
    }
    PText { x: 128; y: 52; face: "small"; color: C.LAVENDER; text: view.cur ? view.cur.kicker : "" }
    PText { x: 128; y: 68; face: "bold"; color: C.PEACH; shadowed: true; text: view.cur ? view.cur.title : "" }
    PText { x: 128; y: 92; color: C.GOLD; shadowed: true; text: view.cur ? view.cur.line : "" }

    // the last game played, on a card (18,65, 284x28)
    Item {
        visible: view.card !== null
        Image { x: 36; y: 130; source: "assets/card.png"; smooth: false }
        // a picture of it, framed (paint::framed_image 22,68, 20x20)
        Item {
            visible: view.card !== null && view.card.image !== ""
            Rectangle { x: 42; y: 138; width: 44; height: 44; color: C.SHADOW }
            Rectangle { x: 42; y: 134; width: 44; height: 44; color: C.SNOW }
            Image {
                x: 44; y: 136; width: 40; height: 40
                source: view.card ? view.card.image : ""
                fillMode: Image.Stretch
                asynchronous: true
            }
        }
        readonly property int tx: view.card && view.card.image !== "" ? 48 : 26
        readonly property int rw: view.card ? m.width("regular", view.card.right) : 0
        PText { x: 2 * parent.tx; y: 138; face: "small"; color: C.LAVENDER; text: view.card ? view.card.label : "" }
        PText {
            x: 2 * parent.tx
            y: 154
            face: "bold"
            text: view.card ? view.card.title : ""
            maxWidth: 296 - parent.tx - (parent.rw > 0 ? parent.rw + 10 : 0)
        }
        PText {
            x: 2 * (296 - parent.rw)
            y: 154
            color: C.LAVENDER
            text: view.card ? view.card.right : ""
        }
    }

    // --- the neighbours (y 107) ----------------------------------------------
    Item {
        visible: view.sel > 0
        Image { x: 16; y: 214; source: "assets/badge-l.png"; smooth: false }
        PText {
            x: 42; y: 214; color: C.LAVENDER; shadowed: true
            text: view.sel > 0 ? view.places[view.sel - 1].title : ""
        }
    }
    Item {
        visible: view.sel + 1 < view.places.length
        PText {
            id: nextName
            x: 2 * (299 - logicalWidth); y: 214; color: C.LAVENDER; shadowed: true
            text: view.sel + 1 < view.places.length ? view.places[view.sel + 1].title : ""
        }
        Image { x: 606; y: 214; source: "assets/badge-r.png"; smooth: false }
    }

    // --- the name bubble (centre 160, y 119, 26 high) --------------------------
    readonly property int bw: view.cur ? Math.max(150, Math.min(280, m.width("bold", view.cur.title) + 24)) : 150
    BorderImage {
        x: 2 * (160 - Math.floor(view.bw / 2))
        y: 238
        width: 2 * view.bw
        height: 56
        source: "assets/bubble.png"
        border { left: 8; right: 8; top: 0; bottom: 0 }
        horizontalTileMode: BorderImage.Repeat
        smooth: false
    }
    Image { x: 2 * (160 - 6); y: 2 * (119 + 24); source: "assets/bubble-pointer.png"; smooth: false }
    PText {
        x: 2 * (160 - Math.floor(logicalWidth / 2)); y: 246
        face: "bold"
        text: view.cur ? view.cur.title : ""
        maxWidth: view.bw - 8
    }
    PText {
        x: 2 * (160 - Math.floor(logicalWidth / 2)); y: 268
        face: "small"
        color: C.LAVENDER
        text: view.cur ? view.cur.sub : ""
    }

    // --- the carousel (parts::carousel at y 160) -------------------------------
    Image { x: 0; y: 342; source: "assets/shelf.png"; smooth: false }
    Repeater {
        model: [-4, -3, -2, -1, 1, 2, 3, 4]
        delegate: Item {
            readonly property int i: view.sel + modelData
            visible: i >= 0 && i < view.places.length
            x: 2 * (160 + modelData * 46 + (modelData > 0 ? 8 : -8) - 16)
            y: 328
            Image { source: "assets/tile32.png"; smooth: false }
            Image {
                x: 8; y: 8
                source: parent.visible ? "assets/icons/" + view.places[parent.i].icon + ".png" : ""
                smooth: false
            }
        }
    }
    Image { x: 260; y: 304; source: "assets/selected.png"; smooth: false; visible: view.cur !== null }
    Image {
        x: 296; y: 326
        source: view.cur ? "assets/icons/" + view.cur.icon + ".png" : ""
        smooth: false
    }

    // --- the scroll bar (parts::hscroll at 10,214, 300 wide) --------------------
    Image { id: track; x: 20; y: 428; source: "assets/htrack.png"; smooth: false }
    readonly property int tbw: track.sourceSize.width / 2
    readonly property int thumbW: Math.max(Math.floor(tbw / Math.max(places.length, 1)), 10)
    BorderImage {
        x: 2 * (10 + Math.floor((view.tbw - view.thumbW) * view.sel / Math.max(view.places.length - 1, 1)))
        y: 428
        width: 2 * view.thumbW
        height: 10
        source: "assets/hthumb.png"
        border { left: 4; right: 4; top: 0; bottom: 0 }
        horizontalTileMode: BorderImage.Repeat
        smooth: false
    }
    PText {
        readonly property string t: (view.sel + 1 < 10 ? "0" : "") + (view.sel + 1) + "/" + (view.places.length < 10 ? "0" : "") + view.places.length
        x: 2 * (310 - logicalWidth); y: 424
        color: C.LAVENDER; shadowed: true
        text: t
    }
}
