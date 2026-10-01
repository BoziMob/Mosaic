import QtQuick
import QtQuick.Window

Window {
  width: 640
  height: 480
  visible: true
  title: qsTr("Mosaic")
  color: "white"

  Text {
    text: "Mosaic"
    color: "black"
    font.pixelSize: 48
    anchors.centerIn: parent
  }
}
