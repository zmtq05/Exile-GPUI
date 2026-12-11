import { title, state, group, colors, label } from "./labels.mjs";
export { title, state, group, colors };

export const step = (action, from, to) => label(action, from, to);
