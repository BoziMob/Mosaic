import QtQuick
import Mosaic

Item {
  HomeScreen {
    anchors.fill: parent
    visible: !SessionController.locked
    enabled: !SessionController.locked
  }

  LockScreen {
    anchors.fill: parent
    z: 1

    visible: SessionController.locked
    enabled: SessionController.locked
    errorMessage: SessionController.error_msg

    onUnlockRequested: (password) => {
      SessionController.requestUnlock(password)
    }
  }
}
