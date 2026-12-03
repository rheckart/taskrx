import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

Item {
    id: root
    property string phase: "Starting"
    property var auth: ({})
    property string problem: ""

    readonly property bool codeSent: !!(root.auth && root.auth.code_sent)
    readonly property bool busy: !!(root.auth && root.auth.busy)
    readonly property string errorText: (root.auth && root.auth.problem) ? root.auth.problem : root.problem

    function syncFields() {
        const a = root.auth || ({})
        if (emailField.text !== (a.email || ""))
            emailField.text = a.email || ""
        if (codeField.text !== (a.code || ""))
            codeField.text = a.code || ""
        if (recoveryKeyField.text !== (a.recovery_key || ""))
            recoveryKeyField.text = a.recovery_key || ""
    }

    Component.onCompleted: syncFields()
    onAuthChanged: syncFields()

    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(parent.width - 48, 460)
        spacing: 12

        Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: "TaskRx"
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
                if (root.codeSent)
                    return "Enter the 6-digit passcode sent to " + (emailField.text.trim() || "your email") + "."
                return "Sign in with your email to sync encrypted reminders across your devices."
            }
            font.pixelSize: 14
            color: theme.textSecondary
            wrapMode: Text.Wrap
        }

        // Step 1: Email address -> Send passcode
        ColumnLayout {
            visible: root.phase !== "Starting" && !root.codeSent
            Layout.fillWidth: true
            Layout.topMargin: 6
            spacing: 8

            Label {
                text: "Email address"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            StyledTextField {
                id: emailField
                objectName: "authEmailInput"
                Layout.fillWidth: true
                enabled: !root.busy
                hint: "you@example.com"
                inputMethodHints: Qt.ImhEmailCharactersOnly | Qt.ImhNoAutoUppercase
                onTextEdited: bridge.dispatch({
                    type: "set_auth_field",
                    field: "email",
                    value: text
                })
                onAccepted: {
                    if (emailField.text.trim().length > 0 && !root.busy) {
                        bridge.dispatch({
                            type: "send_code",
                            email: emailField.text
                        })
                    }
                }
            }

            StyledButton {
                id: sendCodeButton
                objectName: "sendCodeButton"
                Layout.alignment: Qt.AlignHCenter
                Layout.topMargin: 6
                primary: true
                enabled: !root.busy && emailField.text.trim().length > 0
                text: root.busy ? "Sending…" : "Send passcode"
                onClicked: bridge.dispatch({
                    type: "send_code",
                    email: emailField.text
                })
            }
        }

        // Step 2: 6-digit code + optional Recovery Key -> Verify & Sign in
        ColumnLayout {
            visible: root.phase !== "Starting" && root.codeSent
            Layout.fillWidth: true
            Layout.topMargin: 6
            spacing: 8

            Label {
                text: "Passcode"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            StyledTextField {
                id: codeField
                objectName: "authCodeInput"
                Layout.fillWidth: true
                enabled: !root.busy
                hint: "123456"
                inputMethodHints: Qt.ImhDigitsOnly
                onTextEdited: bridge.dispatch({
                    type: "set_auth_field",
                    field: "code",
                    value: text
                })
                onAccepted: {
                    if (codeField.text.trim().length > 0 && !root.busy) {
                        bridge.dispatch({
                            type: "verify_code",
                            email: emailField.text,
                            code: codeField.text,
                            recovery_key: recoveryKeyField.text
                        })
                    }
                }
            }

            Label {
                Layout.topMargin: 4
                text: "Recovery Key (optional)"
                font.pixelSize: 12
                color: theme.textSecondary
            }

            StyledTextField {
                id: recoveryKeyField
                objectName: "authRecoveryKeyInput"
                Layout.fillWidth: true
                enabled: !root.busy
                hint: "TRXK-..."
                onTextEdited: bridge.dispatch({
                    type: "set_auth_field",
                    field: "recovery_key",
                    value: text
                })
                onAccepted: {
                    if (codeField.text.trim().length > 0 && !root.busy) {
                        bridge.dispatch({
                            type: "verify_code",
                            email: emailField.text,
                            code: codeField.text,
                            recovery_key: recoveryKeyField.text
                        })
                    }
                }
            }

            Label {
                objectName: "recoveryKeyHint"
                Layout.fillWidth: true
                text: "Leave empty for a new account, or paste your phone's Recovery Key to decrypt existing data"
                font.pixelSize: 12
                color: theme.textSecondary
                wrapMode: Text.Wrap
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.topMargin: 6
                spacing: 8

                StyledButton {
                    id: changeEmailButton
                    objectName: "changeEmailButton"
                    enabled: !root.busy
                    text: "Use a different email"
                    onClicked: bridge.dispatch({ type: "change_email" })
                }

                Item { Layout.fillWidth: true }

                StyledButton {
                    id: verifyCodeButton
                    objectName: "verifyCodeButton"
                    primary: true
                    enabled: !root.busy && codeField.text.trim().length > 0
                    text: root.busy ? "Verifying…" : "Verify & Sign in"
                    onClicked: bridge.dispatch({
                        type: "verify_code",
                        email: emailField.text,
                        code: codeField.text,
                        recovery_key: recoveryKeyField.text
                    })
                }
            }
        }

        Label {
            id: signInProblem
            objectName: "signInProblem"
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            visible: root.phase !== "Starting" && root.errorText.length > 0
            text: root.errorText
            font.pixelSize: 13
            color: theme.danger
            wrapMode: Text.Wrap
        }
    }
}
