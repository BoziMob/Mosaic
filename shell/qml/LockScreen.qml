import QtQuick
import QtQuick.Controls

Rectangle {
  id: root
  color: "white"

  property string errorMessage: ""
  signal unlockRequested(string password)

  function resetPasswordInput() {
    passwordField.clear()

    if (root.visible)
      passwordField.forceActiveFocus()
  }

  function submitPassword() {
    const password = passwordField.text

    if (password.length === 0)
      return

    passwordField.clear()
    root.unlockRequested(password)

    Qt.callLater(root.resetPasswordInput)
  }

  Component.onCompleted: Qt.callLater(root.resetPasswordInput)
  onVisibleChanged: Qt.callLater(root.resetPasswordInput)

  Column {
    anchors.centerIn: parent
    width: Math.max(0, Math.min(320, root.width - 40))
    spacing: 16

    Label {
      id: clockLabel
      property date currentTime: new Date()

      text: Qt.formatTime(currentTime, "hh:mm")
      color: "Black"
      font.pixelSize: 64
      anchors.horizontalCenter: parent.horizontalCenter

      Timer {
        interval: 1000
        repeat: true
        running: root.visible
        triggeredOnStart: true
        onTriggered: clockLabel.currentTime = new Date()
      }
    }

    TextField {
      id: passwordField
      width: parent.width
      height: width / 3


      horizontalAlignment: TextInput.AlignHCenter
      placeholderText: qsTr("****")
      
      font.pixelSize: 34
      color: "black"
      background: Rectangle {
        color: "white"
        border.width: 2
        border.color: "gainsboro"
      }

      echoMode: TextInput.Password
      inputMethodHints: Qt.ImhHiddenText | Qt.ImhSensitiveData | Qt.ImhNoPredictiveText

      onAccepted: root.submitPassword()
    }

    Label {
      width: parent.width
      text: root.errorMessage
      visible: text.length > 0
      color: "red"
      wrapMode: Text.WordWrap
      horizontalAlignment: Text.AlignHCenter
    }
  }
}
