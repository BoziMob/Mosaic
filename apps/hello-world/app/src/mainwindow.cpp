#include "mainwindow.h"

#include <QLabel>

MainWindow::MainWindow(QWidget *parent)
    : QMainWindow(parent)
{
    QLabel *label = new QLabel(this);
    label->setText("Hello, World!");
    setCentralWidget(label);
}

MainWindow::~MainWindow()
{
}
