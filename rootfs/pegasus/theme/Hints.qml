// SPDX-License-Identifier: GPL-3.0-or-later
// The button hints along the bottom (parts::hints): [{key, label, side}],
// side "left", "centre" or "right"
import QtQuick 2.8
import "Colors.js" as C

Item {
    id: hints

    property var items: []
    readonly property int hy: 223

    width: 640
    height: 480

    Metrics { id: m }

    // x of each hint, as parts::hints places them
    function layout(list) {
        var out = [];
        var lx = 8, rx = 312, total = 0, i, w;
        for (i = 0; i < list.length; i++) {
            w = m.pillWidth(list[i].key, list[i].label);
            if (list[i].side === "left") {
                out.push({ key: list[i].key, label: list[i].label, x: lx, w: w });
                lx += w + 4;
            }
        }
        for (i = 0; i < list.length; i++) {
            w = m.pillWidth(list[i].key, list[i].label);
            if (list[i].side === "right") {
                rx -= w;
                out.push({ key: list[i].key, label: list[i].label, x: rx, w: w });
                rx -= 4;
            }
        }
        var centre = list.filter(function (h) { return h.side === "centre"; });
        for (i = 0; i < centre.length; i++)
            total += m.pillWidth(centre[i].key, centre[i].label) + 4;
        var cx = Math.floor((320 - (total - 4)) / 2);
        for (i = 0; i < centre.length; i++) {
            w = m.pillWidth(centre[i].key, centre[i].label);
            out.push({ key: centre[i].key, label: centre[i].label, x: cx, w: w });
            cx += w + 4;
        }
        return out;
    }

    Repeater {
        model: hints.layout(hints.items)
        delegate: Item {
            x: 2 * modelData.x
            y: 2 * hints.hy
            BorderImage {
                source: "assets/pill.png"
                width: 2 * modelData.w
                height: 34
                border { left: 8; right: 8; top: 0; bottom: 0 }
                horizontalTileMode: BorderImage.Repeat
                smooth: false
            }
            Image {
                id: badge
                x: 8
                y: 4
                source: "assets/badge-" + modelData.key.toLowerCase().replace(/ /g, "") + ".png"
                smooth: false
            }
            PText {
                x: 8 + badge.width + 8
                y: 4
                text: modelData.label
            }
        }
    }
}
