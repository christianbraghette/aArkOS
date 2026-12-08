// SPDX-License-Identifier: GPL-3.0-or-later
// Text in the aArkOS pixel font (ui::pocket::parts::text): face regular,
// bold or small, an optional shadow one logical pixel below, cut with "…"
// past maxWidth (logical pixels). A font pixel is 2x2 screen pixels
// (font.pixelSize 20, see tools/make-pixel-font.py); the top of the item
// is the top of the glyph rows, as with art::text.
import QtQuick 2.8
import "Colors.js" as C

Item {
    id: pt

    property string text
    property color color: C.SNOW
    property string face: "regular"
    property bool shadowed: false
    property color shadow: C.SHADOW
    property int maxWidth: -1
    // the width as art::width counts it (no space after the last glyph)
    readonly property int logicalWidth: text.length > 0 ? Math.round(t.width / 2) - 1 : 0

    width: t.width
    height: t.height

    Text {
        y: 2
        visible: pt.shadowed
        text: t.text
        font: t.font
        color: pt.shadow
        width: t.width
        elide: t.elide
        renderType: t.renderType
    }
    Text {
        id: t
        text: pt.text
        color: pt.color
        font.family: pt.face === "bold" ? "aArkOS Pixel Bold"
                   : pt.face === "small" ? "aArkOS Pixel Small" : "aArkOS Pixel"
        font.pixelSize: 20
        font.kerning: false
        font.hintingPreference: Font.PreferFullHinting
        renderType: Text.NativeRendering
        width: pt.maxWidth > 0 ? Math.min(implicitWidth, pt.maxWidth * 2 + 2) : implicitWidth
        elide: Text.ElideRight
    }
}
