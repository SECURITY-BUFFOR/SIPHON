// The tables of saved files, in the order of their sheets.

/** Those with names are left out of a file without names. */
export type FileTable = { title: string; value: string; names?: boolean };

const table = (title: string, names = false, value = title.toLowerCase()): FileTable => ({ title, value, names });
const NUMBERS = [table('Services'), table('Pages'), table('Choices'), table('Automatic visits', false, 'automatic')];
const DETAILS = ['Forms', 'Answers', 'Passwords', 'Events'].map((title) => table(title, true));

export const OF_CAMPAIGN = [table('Summary'), table('Departments'), ...NUMBERS, table('People', true), ...DETAILS];
export const OF_COMPARISON = [table('Summary'), table('Campaigns'), table('Departments'), ...NUMBERS, table('People', true), table('Gave a password again', true, 'again'), ...DETAILS];
