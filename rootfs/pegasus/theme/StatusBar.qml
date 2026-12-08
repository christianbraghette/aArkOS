// SPDX-License-Identifier: GPL-3.0-or-later
// The top row (parts::status_bar): battery, the title in its tab, the clock
import QtQuick 2.8
import "Colors.js" as C

Item {
    id: bar

    property string title
    property string clock
    // 0-100, or -1: no battery
    property int battery: -1
    property bool charging: false

    width: 640
    height: 32

    Metrics { id: m }

    // the battery (parts::battery at 8,3)
    Item {
        visible: bar.battery >= 0
        x: 16
        y: 6
        Rectangle { x: 0; y: 2; width: 26; height: 14; color: C.LAVENDER }
        Rectangle { x: 26; y: 6; width: 2; height: 6; color: C.LAVENDER }
        Rectangle { x: 2; y: 4; width: 22; height: 10; color: C.NIGHT }
        Rectangle {
            x: 4
            y: 6
            width: 2 * Math.max(1, Math.floor(9 * Math.min(100, Math.max(0, bar.battery)) / 100))
            height: 6
            color: bar.charging ? C.GOLD : bar.battery <= 15 ? C.SUNSET : C.SNOW
        }
        PText { x: 34; y: 0; text: bar.battery + "%"; shadowed: true }
    }

    // the tab: 7 pixels each side of the title (bold, at most 180 wide)
    readonly property int tw: Math.min(m.width("bold", title), 180)
    readonly property int bx: Math.floor((320 - tw) / 2) - 7
    BorderImage {
        source: "assets/tab.png"
        x: 2 * (bar.bx - 1)
        y: 0
        width: 2 * (bar.tw + 16)
        height: 30
        border { left: 8; right: 8; top: 0; bottom: 0 }
        horizontalTileMode: BorderImage.Repeat
        smooth: false
    }
    PText {
        x: 2 * (bar.bx + 7)
        y: 2
        face: "bold"
        text: bar.title
        color: C.PEACH
        shadowed: true
        maxWidth: 180
    }

    // the clock, its right edge at 312
    PText {
        id: clk
        x: 2 * (312 - logicalWidth)
        y: 6
        text: bar.clock
        shadowed: true
    }
}
