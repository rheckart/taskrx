import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material
import QtQuick.Layouts

Popup {
    id: help
    objectName: "help"
    property bool rightToLeft: false
    anchors.centerIn: Overlay.overlay
    modal: true
    focus: true
    padding: 24
    Material.roundedScale: theme.radius

    background: Rectangle {
        color: theme.background
        border.color: theme.border
        border.width: 1
        radius: theme.radius
    }

    ColumnLayout {
        spacing: 10
        LayoutMirroring.enabled: help.rightToLeft
        LayoutMirroring.childrenInherit: true

        Label {
            text: "Keyboard shortcuts"
            font.pixelSize: 16
            font.bold: true
            color: theme.foreground
            Layout.bottomMargin: 4
        }

        Repeater {
            model: [
                { keys: "1 – 6", action: "Switch screen (Today, Catch up, Backlog, Notices, Reminders, Add)" },
                { keys: "Ctrl+R", action: "Refresh Omarchy theme" },
                { keys: "? / F1", action: "Show or hide shortcuts" },
                { keys: "Escape", action: "Close overlay or inline editor" },
                { keys: "Ctrl+W", action: "Close window" },
                { keys: "Ctrl+Q", action: "Quit" }
            ]
            delegate: RowLayout {
                required property var modelData
                spacing: 20

                Label {
                    Layout.preferredWidth: 76
                    text: modelData.keys
                    color: theme.accent
                    font.bold: true
                    font.pixelSize: 13
                }
                Label {
                    text: modelData.action
                    color: theme.foreground
                    font.pixelSize: 13
                }
            }
        }
    }
}
