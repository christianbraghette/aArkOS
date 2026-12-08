// SPDX-License-Identifier: GPL-3.0-or-later
// aArkOS: Pegasus's menu, in place of src/frontend/MenuLayer.qml (build.sh
// copies it into the sources before building; main.qml gives it the focus
// on START, or on B in a theme that leaves B alone). The page itself is the
// aArkOS theme's PegasusMenu.qml, whatever theme is in use, loaded the first
// time it is opened: it costs nothing at start.
import QtQuick 2.8

FocusScope {
    id: root

    signal close()
    // main.qml listens to these; power is the system menu's (FN)
    signal requestShutdown()
    signal requestSuspend()
    signal requestReboot()
    signal requestQuit()

    anchors.fill: parent
    visible: focus
    enabled: focus
    onFocusChanged: {
        if (!focus)
            return;
        if (page.item)
            page.item.open();
        else
            page.source = "file:///usr/share/pegasus-frontend/themes/aarkos/PegasusMenu.qml";
    }

    Loader {
        id: page
        anchors.centerIn: parent
        focus: true
        onLoaded: item.open()
    }
    Connections {
        target: page.item
        function onClose() { root.close(); }
    }
}
