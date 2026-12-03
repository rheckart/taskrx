import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: root
    property string phase: "Starting"
    property string problem: ""

    signal signInRequested()
    signal cancelSignInRequested()

    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 460)
        spacing: 14

        Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: root.phase === "SigningIn"
                  ? "Finish signing in in your browser"
                  : "TaskRx"
            font.pixelSize: 24
            font.bold: true
            color: theme.foreground
            wrapMode: Text.Wrap
        }

        Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: {
                if (root.phase === "Starting")
                    return "Opening…"
                if (root.phase === "SigningIn")
                    return "TaskRx is waiting for the browser to come back."
                return "Sign in with the account your phone uses. Your browser will open."
            }
            font.pixelSize: 14
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        StyledButton {
            id: signInButton
            objectName: "signInButton"
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: 6
            visible: root.phase === "SignedOut"
            primary: true
            text: "Sign in"
            onClicked: root.signInRequested()
        }

        StyledButton {
            id: cancelSignInButton
            objectName: "cancelSignInButton"
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: 6
            visible: root.phase === "SigningIn"
            primary: false
            text: "Cancel"
            onClicked: root.cancelSignInRequested()
        }

        Label {
            id: signInProblem
            objectName: "signInProblem"
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            visible: root.phase === "SignedOut" && root.problem.length > 0
            text: root.problem
            font.pixelSize: 13
            color: theme.danger
            wrapMode: Text.Wrap
        }
    }
}
