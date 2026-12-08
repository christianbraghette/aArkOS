// SPDX-License-Identifier: GPL-3.0-or-later
// Widths of text in logical pixels (art::width), for placing things before
// they are drawn: hints, the bubble, the top row's tab
import QtQuick 2.8

Item {
    FontMetrics { id: regular; font.family: "aArkOS Pixel"; font.pixelSize: 20; font.kerning: false }
    FontMetrics { id: bold; font.family: "aArkOS Pixel Bold"; font.pixelSize: 20; font.kerning: false }
    FontMetrics { id: small; font.family: "aArkOS Pixel Small"; font.pixelSize: 20; font.kerning: false }

    function width(face, s) {
        if (!s || s.length === 0)
            return 0;
        var m = face === "bold" ? bold : face === "small" ? small : regular;
        return Math.round(m.advanceWidth(s) / 2) - 1;
    }
    // a button's key cap (parts::badge)
    function badgeWidth(key) {
        return Math.max(width("small", key) + 6, 9);
    }
    // a hint in its frame (parts::pill_width)
    function pillWidth(key, label) {
        return badgeWidth(key) + 4 + width("regular", label) + 10;
    }
}
