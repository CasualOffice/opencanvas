// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

import { createStore } from "../lib/store";

/** Runs whose text is still being typed out on this screen (./typing). */
export const typingRuns = createStore<string[]>([]);
