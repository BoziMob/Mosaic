#include "mainwindow.h"

#include <QHBoxLayout>
#include <QLabel>
#include <QPixmap>
#include <QPushButton>
#include <QVBoxLayout>

MainWindow::MainWindow(QWidget *parent)
    : QMainWindow(parent)
{
    setWindowTitle(tr("Pet Simulator"));

    auto *content = new QWidget(this);
    auto *layout = new QVBoxLayout(content);
    auto *image = new QLabel(content);
    const QPixmap photo(":/pet-simulator/pet.png");
    if (!photo.isNull())
        image->setPixmap(photo.scaled(160, 160, Qt::KeepAspectRatio, Qt::SmoothTransformation));
    image->setAlignment(Qt::AlignCenter);
    image->setVisible(!photo.isNull());
    auto *status = new QLabel(tr("Your pet is ready."), content);
    status->setAlignment(Qt::AlignCenter);
    status->setWordWrap(true);

    auto *pet = new QPushButton(tr("Pet"), content);
    auto *feed = new QPushButton(tr("Feed"), content);
    auto *buttons = new QHBoxLayout;
    buttons->addStretch();
    buttons->addWidget(pet);
    buttons->addWidget(feed);
    buttons->addStretch();

    layout->addStretch();
    layout->addWidget(image);
    layout->addWidget(status);
    layout->addLayout(buttons);
    layout->addStretch();
    setCentralWidget(content);

    connect(pet, &QPushButton::clicked, status, [status] {
        status->setText(tr("You petted your pet."));
    });
    connect(feed, &QPushButton::clicked, status, [status] {
        status->setText(tr("You fed your pet."));
    });
}
