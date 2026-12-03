import QtQuick
import QtQuick.Controls
import QtQuick.Controls.Material

TextField {
    id: field
    property string hint: ""

    Material.roundedScale: theme.radius
    color: theme.foreground
    selectionColor: theme.accent
    selectedTextColor: theme.accentForeground
    implicitHeight: 38
    leftPadding: 12
    rightPadding: 12
    topPadding: 8
    bottomPadding: 8
    verticalAlignment: TextInput.AlignVCenter

    background: Rectangle {
        implicitHeight: 38
        radius: Math.min(8, theme.radius)
        color: theme.background
        border.width: field.activeFocus ? 2 : 1
        border.color: field.activeFocus ? theme.accent : theme.border
    }

    Label {
        anchors.fill: parent
        leftPadding: field.leftPadding
        rightPadding: field.rightPadding
        verticalAlignment: Text.AlignVCenter
        text: field.hint
        font: field.font
        color: theme.textSecondary
        elide: Text.ElideRight
        visible: field.length === 0 && field.preeditText.length === 0 && field.hint.length > 0
    }
}
