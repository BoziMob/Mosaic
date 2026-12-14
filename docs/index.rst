Mosaic documentation
====================

.. image:: mosaic-logo.jpg
   :alt: Mosaic logo
   :width: 72px

Mosaic is a lightweight Linux system shell built with Yocto Project and Qt 6
Widgets for industrial embedded devices. Its architecture separates the shell,
user applications and background services. Developers package Qt Widgets or
software-rendered Qt Quick applications without changing shared shell source.
See :doc:`applications` for the toolkit and display integration contract.

.. figure:: images/home.png
   :alt: Mosaic launcher listing Example Application, Hello Application and Pet Simulator.
   :width: 100%
   :align: center

   Application launcher in QEMU ARM64.

.. toctree::
   :maxdepth: 2

   mosiac-structure
   building
   applications
   notifications
   app-generation
   documentation
