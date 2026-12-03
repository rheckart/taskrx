import QtQuick
import QtQuick.Layouts

Rectangle {
    id: card
    property bool highlighted: false
    default property alias content: innerColumn.data

    implicitHeight: innerColumn.implicitHeight + 20
    radius: theme.radius
    color: theme.surface
    border.width: 1
    border.color: highlighted ? theme.accent : theme.border

    ColumnLayout {
        id: innerColumn
        anchors.fill: parent
        anchors.leftMargin: 12
        anchors.rightMargin: 12
        anchors.topMargin: 10
        anchors.bottomMargin: 10
        spacing: 8
    }
}
