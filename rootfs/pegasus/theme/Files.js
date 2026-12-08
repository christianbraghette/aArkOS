// SPDX-License-Identifier: GPL-3.0-or-later
// The few local files the theme reads and writes, through QML's
// XMLHttpRequest on file:// URLs (allowed by QML_XHR_ALLOW_FILE_READ/WRITE,
// set by /usr/libexec/r36s/pegasus)
.pragma library

// read(path, done): done(text), "" when it can't be read
function read(path, done) {
    var x = new XMLHttpRequest();
    x.onreadystatechange = function () {
        if (x.readyState === XMLHttpRequest.DONE)
            done(x.status === 200 || x.status === 0 ? (x.responseText || "") : "");
    };
    try {
        x.open("GET", "file://" + path);
        x.send();
    } catch (e) {
        done("");
    }
}

// write(path, text): replace the file (or write to a FIFO)
function write(path, text) {
    var x = new XMLHttpRequest();
    try {
        x.open("PUT", "file://" + path);
        x.send(text);
    } catch (e) {
        console.warn("aArkOS theme: cannot write " + path + ": " + e);
    }
}

// key=value lines (C5) as an object
function parseSettings(text) {
    var out = {};
    text.split("\n").forEach(function (l) {
        var i = l.indexOf("=");
        if (i > 0)
            out[l.substring(0, i).trim()] = l.substring(i + 1).trim();
    });
    return out;
}

// the recents (C2: "<core><TAB><rom>" a line, the most recent first): the rom paths
function parseRecents(text) {
    return text.split("\n").map(function (l) {
        var i = l.indexOf("\t");
        return i >= 0 ? l.substring(i + 1) : "";
    }).filter(function (p) { return p !== ""; });
}
