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
      text: qsTr("Mosaic")
      color: "Black"
      font.pixelSize: 44
      anchors.horizontalCenter: parent.horizontalCenter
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
