import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import PixelCommander

ApplicationWindow {
    width: 1100; height: 700; visible: true
    title: "PixelCommander"
    RowLayout {
        anchors.fill: parent; spacing: 2
        Repeater {
            model: 2
            ColumnLayout {
                Layout.fillWidth: true; Layout.fillHeight: true
                Panel { id: panel }
                TextField { Layout.fillWidth: true; text: panel.path; readOnly: true }
                ListView {
                    id: list; Layout.fillWidth: true; Layout.fillHeight: true; clip: true
                    model: panel.entries; focus: index === 0
                    highlight: Rectangle { color: palette.highlight }
                    delegate: ItemDelegate {
                        width: ListView.view.width; height: 22; text: modelData
                        onDoubleClicked: panel.open(modelData)
                        onClicked: list.currentIndex = index
                    }
                    Keys.onReturnPressed: panel.open(model[currentIndex])
                    Keys.onPressed: (e) => { if (e.key === Qt.Key_Backspace) panel.open("[..]") }
                }
            }
        }
    }
}
