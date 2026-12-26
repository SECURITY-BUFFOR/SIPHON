import { reactive } from 'vue';
import type { AgentSetup } from '@/api/types';

/** Setup commands by agent, as long as this page is open: the server tells each only once. */
export const setups = reactive(new Map<string, AgentSetup>());
