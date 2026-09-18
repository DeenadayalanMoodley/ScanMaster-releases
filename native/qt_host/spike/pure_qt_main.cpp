// Pure-Qt QTextEdit test - no Win32 reparenting, no Rust, no shim.
// QApplication + a top-level QTextEdit + exec(). This is exactly the
// program BookMaster's editor runs at heart, so NVDA behavior against
// it tells us whether Qt itself exposes the widget as an edit
// control to UIA, independently of anything we build on top.
#include <QApplication>
#include <QTextEdit>

int main(int argc, char** argv)
{
    QApplication app(argc, argv);
    QTextEdit editor;
    editor.setWindowTitle("Pure Qt QTextEdit (no shim, no Rust)");
    editor.setAcceptRichText(true);
    editor.setPlainText(
        "Pure Qt baseline.\n"
        "If NVDA says 'edit' when you focus here, Qt exposes this as an edit control.\n"
        "Type below to verify keyboard input works.\n");
    editor.resize(900, 600);
    editor.show();
    return app.exec();
}
