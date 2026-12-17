Build documentation
===================

Install Sphinx once from the repository root:

.. code-block:: bash

   python3 -m venv .venv-docs
   .venv-docs/bin/python -m pip install -r docs/requirements.txt

Build the HTML documentation:

.. code-block:: bash

   .venv-docs/bin/sphinx-build -W --keep-going -b html docs docs/_build

Open ``docs/_build/index.html`` in a browser.

Diagrams
--------

Edit the PlantUML sources in ``docs/diagrams/`` and commit the rendered SVGs
with them. With PlantUML and Graphviz installed, run from the repository
root:

.. code-block:: bash

   plantuml -tsvg -nometadata docs/diagrams/*.puml

Sphinx uses the SVGs directly.
