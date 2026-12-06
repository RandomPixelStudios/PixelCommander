"""Application entry point."""
import argparse
import os
import signal
import sys


def main():
    parser = argparse.ArgumentParser(prog="pixelcommander", description="Two-panel file manager")
    parser.add_argument("left", nargs="?", help="Start folder left")
    parser.add_argument("right", nargs="?", help="Start folder right")
    parser.add_argument("--self-test", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.self_test:
        return _self_test()

    from .qt import QtWidgets, QtGui, QtCore, qexec
    QtWidgets.QApplication.setApplicationName("PixelCommander")
    QtWidgets.QApplication.setOrganizationName("pixelcommander")
    if hasattr(QtGui.QGuiApplication, "setDesktopFileName"):
        QtGui.QGuiApplication.setDesktopFileName("pixelcommander")
    app = QtWidgets.QApplication(sys.argv)
    signal.signal(signal.SIGINT, signal.SIG_DFL)

    from .config import config
    from .utils import apply_theme
    from . import setup_wizard
    apply_theme(config.get("theme", "system"))
    if not setup_wizard.run_if_needed():
        return
    from .mainwindow import PixelCommander
    w = PixelCommander(os.path.abspath(args.left) if args.left else None,
                       os.path.abspath(args.right) if args.right else None)
    w.show()
    sys.exit(qexec(app))


def _self_test():
    """Build check: open the main window briefly, exit 0 if everything loads (used by the Windows build)."""
    import traceback
    os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
    try:
        from .qt import QtWidgets, QtCore
        from . import ftpfs, sftpfs, vfs  # noqa: F401
        from .mainwindow import PixelCommander
        app = QtWidgets.QApplication(sys.argv[:1])
        w = PixelCommander()
        w.show()
        QtCore.QTimer.singleShot(1500, app.quit)
        app.exec()
        print("self-test ok, paramiko:", sftpfs.available())
        sys.stdout.flush()
        os._exit(0 if sftpfs.available() else 2)
    except BaseException:  # noqa: BLE001
        traceback.print_exc()
        sys.stderr.flush()
        os._exit(1)


if __name__ == "__main__":
    main()
