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
