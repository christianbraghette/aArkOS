// SPDX-License-Identifier: GPL-3.0-or-later
// aArkOS: Pegasus's loading screen, in place of src/frontend/SplashLayer.qml
// (build.sh copies it into the sources before building; main.qml binds
// progress, showDataProgressText and stage). The system splash
// (/usr/share/r36s/splash.ppm, tools/make-splash.py) with its message under
// the emblem, as r36s-sysmenu draws its own: a line in SNOW at logical y
// 188, a level of 16 blocks (ui::pocket::parts::segments) at 202 filled by
// the scan's real progress, the scan's stage in Small at 214. No
// animation. Fonts and colours are the aArkOS theme's.
import QtQuick 2.8
import "file:///usr/share/pegasus-frontend/themes/aarkos/Colors.js" as C

Rectangle {
    id: root
    color: "black"
    anchors.fill: parent

    property real progress: 0
    property bool showDataProgressText: true
    property string stage

    readonly property string themeDir: "file:///usr/share/pegasus-frontend/themes/aarkos/"
    FontLoader { id: fRegular; source: root.themeDir + "assets/fonts/aarkos-pixel-regular.ttf" }
    FontLoader { id: fSmall; source: root.themeDir + "assets/fonts/aarkos-pixel-small.ttf" }

    // 320x240 logical pixels at 2x, centred
    Item {
        id: screen
        width: 640
        height: 480
        anchors.centerIn: parent

        Image {
            anchors.fill: parent
            source: "file:///usr/share/r36s/splash.ppm"
            smooth: false
        }

        Item {
            anchors.fill: parent
            visible: fRegular.status === FontLoader.Ready && fSmall.status === FontLoader.Ready

            Line {
                y: 2 * 188
                text: root.showDataProgressText ? "Loading games…" : "Starting…"
                family: "aArkOS Pixel"
                color: C.SNOW
                shadow: C.SHADOW
            }

            // the level: blocks of 5x7 every 6, PINK to GOLD when lit, LAKE
            // when not, each with a shadow one pixel below
            Item {
                readonly property int n: 16
                readonly property int on: Math.floor((Math.round(root.progress * 100) * n + 50) / 100)
                id: level
                x: 2 * (160 - Math.floor((n * 6 - 1) / 2))
                y: 2 * 202
                Repeater {
                    model: level.n
                    Item {
                        readonly property bool lit: index < level.on
                        readonly property var ramp: [C.PINK, C.PINK, C.PEACH, C.PEACH, C.GOLD]
                        x: 2 * 6 * index
                        Rectangle { y: 2; width: 10; height: 14; color: C.SHADOW }
                        Rectangle {
                            width: 10; height: 14
                            color: lit ? ramp[Math.floor(index * 5 / level.n)] : C.LAKE
                        }
                        Rectangle { visible: lit; width: 10; height: 2; color: C.SNOW }
                        Rectangle { visible: lit; y: 12; width: 10; height: 2; color: C.PINK_LIP }
                    }
                }
            }

            Line {
                y: 2 * 214
                visible: root.showDataProgressText
                text: root.stage.toUpperCase()
                family: "aArkOS Pixel Small"
                color: C.LAVENDER
            }
        }
    }

    // a line of pixel text centred on the screen as parts::text_c centres
    // it (the width without the space after the last glyph), with a shadow
    // one logical pixel below; a font pixel is 2x2 screen pixels
    // (font.pixelSize 20, tools/make-pixel-font.py). Colours as properties:
    // an inline component does not see the file's script imports.
    component Line: Item {
        property string text
        property string family
        property color color
        property color shadow: "transparent"
        readonly property int logicalWidth: t.text.length > 0 ? Math.round(t.width / 2) - 1 : 0
        x: 2 * (160 - Math.floor(logicalWidth / 2))
        Text {
            y: 2
            text: t.text
            font: t.font
            color: parent.shadow
            renderType: t.renderType
        }
        Text {
            id: t
            text: parent.text
            color: parent.color
            font.family: parent.family
            font.pixelSize: 20
            font.kerning: false
            font.hintingPreference: Font.PreferFullHinting
            renderType: Text.NativeRendering
        }
    }
}
