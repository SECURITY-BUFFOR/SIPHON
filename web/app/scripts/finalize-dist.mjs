// Moves the built index.html next to the static directory, where the server looks for it.
import { renameSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const dist = new URL('../../dist/', import.meta.url);
renameSync(fileURLToPath(new URL('static/index.html', dist)), fileURLToPath(new URL('index.html', dist)));
