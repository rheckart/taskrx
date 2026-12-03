import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material

Button {
    id: control
    property bool primary: false
    property bool compact: false

    highlighted: primary
    Material.roundedScale: theme.radius
    focusPolicy: Qt.NoFocus
    leftPadding: compact ? 10 : 12
    rightPadding: compact ? 10 : 12
    topPadding: compact ? 4 : 6
    bottomPadding: compact ? 4 : 6
    implicitHeight: compact ? 28 : 32
    opacity: enabled ? 1.0 : 0.45

    background: Rectangle {
        implicitWidth: control.compact ? 30 : 56
        implicitHeight: control.compact ? 28 : 32
        radius: Math.min(8, theme.radius)
        color: {
            if (control.primary) {
                if (control.down)
                    return Qt.darker(theme.accent, 1.12)
                if (control.hovered)
                    return Qt.lighter(theme.accent, 1.08)
                return theme.accent
            }
            if (control.down)
                return theme.colors.selection
            if (control.hovered)
                return theme.hover
            return theme.surface
        }
        border.width: 1
        border.color: control.primary ? theme.accent : theme.border
    }

    contentItem: Label {
        text: control.text
        font: control.font
        color: control.primary ? theme.accentForeground : theme.foreground
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
    }
}
