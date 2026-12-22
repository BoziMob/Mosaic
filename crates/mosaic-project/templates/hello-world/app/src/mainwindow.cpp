#include "mainwindow.h"

#include <QLabel>

MainWindow::MainWindow(QWidget *parent)
    : QMainWindow(parent)
{
    QLabel *label = new QLabel(this);
    label->setText("Hello, World!");
    label->setAlignment(Qt::AlignCenter);
    QFont font = label->font();
    font.setPointSize(32);
    label->setFont(font);
    setCentralWidget(label);
}

MainWindow::~MainWindow()
{
}
