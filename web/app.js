import init from './gachascribe_web.js';
try { await init(); } catch (e) { document.getElementById('loading').textContent = 'Ouverture impossible : ' + e; }
