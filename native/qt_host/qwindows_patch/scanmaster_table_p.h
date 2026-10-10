// Copyright (C) 2026 ScanMaster contributors
// SPDX-License-Identifier: LGPL-3.0-only
//
// Tables in the editor as a real grid for screen readers.
//
// Qt's QTextEdit accessibility exposes the text only: a QTextTable inside it
// has no accessible of its own, so a text range in a table cell said it was
// in "the edit" and NVDA could tell neither the row nor the column. Here
// each QTextTable gets an accessible with role Table (QAccessibleTableInterface:
// rows, columns, cellAt) and each cell one with role Cell
// (QAccessibleTableCellInterface: row, column, spans, header cells), whose
// parent chain leads back to the edit. Qt's own UIA providers then present
// them with the Grid/Table and GridItem/TableItem patterns. The patched
// text range's GetEnclosingElement returns the cell (or table) a range lies
// in - what NVDA reads "row 2, column 3" and the table size from - and the
// text provider's RangeFromChild maps a cell back to its text, for NVDA's
// table navigation commands.
//
// Included by the patched qwindowsuiatextrangeprovider.cpp and
// qwindowsuiatextprovider.cpp. Everything is inline, so the registry below
// is one for the whole plugin.

#include <algorithm>
#include <QAbstractScrollArea>
#include <QAccessible>
#include <QAccessibleInterface>
#include <QHash>
#include <QPointer>
#include <QScrollBar>
#include <QTextDocument>
#include <QAbstractTextDocumentLayout>
#include <QTextEdit>
#include <QTextTable>
#include <QWidget>
#include <QWindow>

namespace ScanMasterUia {

class TableAccessible;

struct TableKey {
    const QTextTable *table;
    int row;    // -1 for the table itself
    int column;
    bool operator==(const TableKey &o) const { return table == o.table && row == o.row && column == o.column; }
};
inline size_t qHash(const TableKey &k, size_t seed = 0)
{
    return ::qHash(quintptr(k.table), seed) ^ ::qHash(k.row * 4099 + k.column, seed);
}

// The accessibles made so far, by table and cell.
inline QHash<TableKey, QAccessible::Id> &tableRegistry()
{
    static QHash<TableKey, QAccessible::Id> registry;
    return registry;
}

inline QAccessibleInterface *tableAccessibleFor(QTextEdit *edit, QTextTable *table);
inline QAccessibleInterface *cellAccessibleFor(QTextEdit *edit, QTextTable *table, int row, int column);

// `r` (document coordinates) on screen.
inline QRect documentRectOnScreen(QTextEdit *edit, QRectF r)
{
    if (!edit || !edit->viewport()) return QRect();
    r.translate(-edit->horizontalScrollBar()->value(), -edit->verticalScrollBar()->value());
    const QPoint topLeft = edit->viewport()->mapToGlobal(r.topLeft().toPoint());
    return QRect(topLeft, r.size().toSize());
}

class CellAccessible : public QAccessibleInterface, public QAccessibleTableCellInterface
{
public:
    CellAccessible(QTextEdit *edit, QTextTable *table, int row, int column)
        : m_edit(edit), m_table(table), m_row(row), m_column(column) {}

    QTextTableCell cell() const
    {
        return m_table ? m_table->cellAt(m_row, m_column) : QTextTableCell();
    }

    // QAccessibleInterface
    bool isValid() const override
    {
        return m_edit && m_table && m_row < m_table->rows() && m_column < m_table->columns() && cell().isValid();
    }
    QObject *object() const override { return nullptr; }
    QWindow *window() const override
    {
        return m_edit && m_edit->window() ? m_edit->window()->windowHandle() : nullptr;
    }
    QAccessibleInterface *childAt(int, int) const override { return nullptr; }
    QAccessibleInterface *parent() const override { return tableAccessibleFor(m_edit, m_table); }
    QAccessibleInterface *child(int) const override { return nullptr; }
    int childCount() const override { return 0; }
    int indexOfChild(const QAccessibleInterface *) const override { return -1; }
    QString text(QAccessible::Text) const override { return QString(); }
    void setText(QAccessible::Text, const QString &) override {}
    QRect rect() const override
    {
        const QTextTableCell c = cell();
        if (!m_edit || !c.isValid()) return QRect();
        // From the cell's first to its last cursor position.
        const QRect a = m_edit->cursorRect(c.firstCursorPosition());
        const QRect b = m_edit->cursorRect(c.lastCursorPosition());
        QRect r = a.united(b);
        r.moveTopLeft(m_edit->viewport()->mapToGlobal(r.topLeft()));
        return r;
    }
    QAccessible::Role role() const override { return QAccessible::Cell; }
    QAccessible::State state() const override
    {
        QAccessible::State s;
        s.readOnly = m_edit && m_edit->isReadOnly();
        return s;
    }
    void *interface_cast(QAccessible::InterfaceType t) override
    {
        if (t == QAccessible::TableCellInterface)
            return static_cast<QAccessibleTableCellInterface *>(this);
        return nullptr;
    }

    // QAccessibleTableCellInterface
    bool isSelected() const override { return false; }
    QList<QAccessibleInterface *> columnHeaderCells() const override
    {
        QList<QAccessibleInterface *> out;
        if (!m_table) return out;
        const int headers = m_table->format().headerRowCount();
        for (int r = 0; r < headers && r < m_row; ++r) {
            if (QAccessibleInterface *h = cellAccessibleFor(m_edit, m_table, r, columnIndex()))
                out.append(h);
        }
        return out;
    }
    QList<QAccessibleInterface *> rowHeaderCells() const override { return {}; }
    int columnIndex() const override { const QTextTableCell c = cell(); return c.isValid() ? c.column() : m_column; }
    int rowIndex() const override { const QTextTableCell c = cell(); return c.isValid() ? c.row() : m_row; }
    int columnExtent() const override { const QTextTableCell c = cell(); return c.isValid() ? c.columnSpan() : 1; }
    int rowExtent() const override { const QTextTableCell c = cell(); return c.isValid() ? c.rowSpan() : 1; }
    QAccessibleInterface *table() const override { return tableAccessibleFor(m_edit, m_table); }

    QPointer<QTextEdit> m_edit;
    QPointer<QTextTable> m_table;
    int m_row;
    int m_column;
};

class TableAccessible : public QAccessibleInterface, public QAccessibleTableInterface
{
public:
    TableAccessible(QTextEdit *edit, QTextTable *table) : m_edit(edit), m_table(table) {}

    // QAccessibleInterface
    bool isValid() const override { return m_edit && m_table; }
    QObject *object() const override { return nullptr; }
    QWindow *window() const override
    {
        return m_edit && m_edit->window() ? m_edit->window()->windowHandle() : nullptr;
    }
    QAccessibleInterface *childAt(int, int) const override { return nullptr; }
    QAccessibleInterface *parent() const override
    {
        return m_edit ? QAccessible::queryAccessibleInterface(m_edit.data()) : nullptr;
    }
    QAccessibleInterface *child(int index) const override
    {
        const int columns = columnCount();
        if (!m_table || columns <= 0 || index < 0) return nullptr;
        return cellAt(index / columns, index % columns);
    }
    int childCount() const override { return m_table ? m_table->rows() * m_table->columns() : 0; }
    int indexOfChild(const QAccessibleInterface *child) const override
    {
        const auto *c = dynamic_cast<const CellAccessible *>(child);
        if (!c || c->m_table != m_table) return -1;
        return c->m_row * columnCount() + c->m_column;
    }
    QString text(QAccessible::Text) const override { return QString(); }
    void setText(QAccessible::Text, const QString &) override {}
    QRect rect() const override
    {
        if (!m_edit || !m_table || !m_edit->document()->documentLayout()) return QRect();
        return documentRectOnScreen(m_edit, m_edit->document()->documentLayout()->frameBoundingRect(m_table));
    }
    QAccessible::Role role() const override { return QAccessible::Table; }
    QAccessible::State state() const override
    {
        QAccessible::State s;
        s.readOnly = m_edit && m_edit->isReadOnly();
        return s;
    }
    void *interface_cast(QAccessible::InterfaceType t) override
    {
        if (t == QAccessible::TableInterface)
            return static_cast<QAccessibleTableInterface *>(this);
        return nullptr;
    }

    // QAccessibleTableInterface
    QAccessibleInterface *caption() const override { return nullptr; }
    QAccessibleInterface *summary() const override { return nullptr; }
    QAccessibleInterface *cellAt(int row, int column) const override
    {
        if (!m_table || row < 0 || column < 0 || row >= m_table->rows() || column >= m_table->columns()) return nullptr;
        // A merged cell answers for every position it covers.
        const QTextTableCell c = m_table->cellAt(row, column);
        if (!c.isValid()) return nullptr;
        return cellAccessibleFor(m_edit, m_table, c.row(), c.column());
    }
    int selectedCellCount() const override { return 0; }
    QList<QAccessibleInterface *> selectedCells() const override { return {}; }
    QString columnDescription(int) const override { return QString(); }
    QString rowDescription(int) const override { return QString(); }
    int selectedColumnCount() const override { return 0; }
    int selectedRowCount() const override { return 0; }
    int columnCount() const override { return m_table ? m_table->columns() : 0; }
    int rowCount() const override { return m_table ? m_table->rows() : 0; }
    QList<int> selectedColumns() const override { return {}; }
    QList<int> selectedRows() const override { return {}; }
    bool isColumnSelected(int) const override { return false; }
    bool isRowSelected(int) const override { return false; }
    bool selectRow(int) override { return false; }
    bool selectColumn(int) override { return false; }
    bool unselectRow(int) override { return false; }
    bool unselectColumn(int) override { return false; }
    void modelChange(QAccessibleTableModelChangeEvent *) override {}

    QPointer<QTextEdit> m_edit;
    QPointer<QTextTable> m_table;
};

// The accessible for `key`, made (and registered with Qt, which owns it)
// the first time. When the table goes, so do its accessibles.
inline QAccessibleInterface *registeredAccessible(const TableKey &key, QTextEdit *edit, QTextTable *table)
{
    auto &registry = tableRegistry();
    if (const auto it = registry.constFind(key); it != registry.constEnd()) {
        if (QAccessibleInterface *iface = QAccessible::accessibleInterface(it.value()))
            return iface;
        registry.erase(it);
    }
    QAccessibleInterface *iface = key.row < 0
        ? static_cast<QAccessibleInterface *>(new TableAccessible(edit, table))
        : static_cast<QAccessibleInterface *>(new CellAccessible(edit, table, key.row, key.column));
    const QAccessible::Id id = QAccessible::registerAccessibleInterface(iface);
    const bool first = !std::any_of(registry.keyBegin(), registry.keyEnd(), [&](const TableKey &k) { return k.table == table; });
    registry.insert(key, id);
    if (first) {
        QObject::connect(table, &QObject::destroyed, [table]() {
            auto &reg = tableRegistry();
            for (auto it = reg.begin(); it != reg.end();) {
                if (it.key().table == table) {
                    QAccessible::deleteAccessibleInterface(it.value());
                    it = reg.erase(it);
                } else {
                    ++it;
                }
            }
        });
    }
    return iface;
}

inline QAccessibleInterface *tableAccessibleFor(QTextEdit *edit, QTextTable *table)
{
    if (!edit || !table) return nullptr;
    return registeredAccessible({table, -1, -1}, edit, table);
}

inline QAccessibleInterface *cellAccessibleFor(QTextEdit *edit, QTextTable *table, int row, int column)
{
    if (!edit || !table) return nullptr;
    return registeredAccessible({table, row, column}, edit, table);
}

// The innermost table holding document position `pos`, and its cell.
inline QTextTable *tableAt(QTextDocument *doc, int pos, QTextTableCell *cellOut)
{
    QTextCursor c(doc);
    c.setPosition(qBound(0, pos, qMax(0, doc->characterCount() - 1)));
    QTextTable *table = c.currentTable();
    if (table && cellOut) *cellOut = table->cellAt(c);
    return table;
}

// The cell a text range [start, end) lies in, else the table it lies in,
// else null (the edit itself encloses it).
inline QAccessibleInterface *enclosingTableElement(QAccessibleInterface *accessible, int start, int end)
{
    QTextEdit *edit = accessible ? qobject_cast<QTextEdit *>(accessible->object()) : nullptr;
    if (!edit || !edit->document()) return nullptr;
    QTextDocument *doc = edit->document();
    QTextTableCell first, last;
    QTextTable *table = tableAt(doc, start, &first);
    if (!table || !first.isValid()) return nullptr;
    const int lastPos = qMax(start, end - 1);
    QTextTable *lastTable = tableAt(doc, lastPos, &last);
    if (lastTable == table && last.isValid() && last.row() == first.row() && last.column() == first.column())
        return cellAccessibleFor(edit, table, first.row(), first.column());
    // A range over several cells of one table (a whole row, say).
    if (lastTable == table)
        return tableAccessibleFor(edit, table);
    return nullptr;
}

// For RangeFromChild: the text of `child` (one of our cells or tables) in
// the edit `accessible`, as [start, end).
inline bool rangeOfTableElement(QAccessibleInterface *accessible, IRawElementProviderSimple *child, int *start, int *end)
{
    if (!child || !accessible) return false;
    QTextEdit *edit = qobject_cast<QTextEdit *>(accessible->object());
    if (!edit) return false;
    ComPtr<IUnknown> childUnknown;
    if (FAILED(child->QueryInterface(IID_PPV_ARGS(&childUnknown)))) return false;
    const auto &registry = tableRegistry();
    for (auto it = registry.constBegin(); it != registry.constEnd(); ++it) {
        QAccessibleInterface *iface = QAccessible::accessibleInterface(it.value());
        if (!iface || !iface->isValid()) continue;
        ComPtr<QWindowsUiaMainProvider> provider = QWindowsUiaMainProvider::providerForAccessible(iface);
        ComPtr<IUnknown> providerUnknown;
        if (!provider || FAILED(provider->QueryInterface(IID_PPV_ARGS(&providerUnknown)))) continue;
        if (providerUnknown.Get() != childUnknown.Get()) continue;
        if (auto *cell = dynamic_cast<CellAccessible *>(iface)) {
            if (cell->m_edit != edit) return false;
            const QTextTableCell c = cell->cell();
            if (!c.isValid()) return false;
            *start = c.firstPosition();
            *end = c.lastPosition();
            return true;
        }
        if (auto *table = dynamic_cast<TableAccessible *>(iface)) {
            if (table->m_edit != edit || !table->m_table) return false;
            *start = table->m_table->firstPosition();
            *end = table->m_table->lastPosition();
            return true;
        }
    }
    return false;
}

} // namespace ScanMasterUia
