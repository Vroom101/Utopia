import { createContext, useContext } from 'react';

/** Verified native strategy names by Seat (from the supplied Qual2 roster). Empty when no roster was verified.
 *  Native strategy identity only: unrelated to ENS names and to authenticated participant admission. */
const Names = createContext<ReadonlyMap<string, string>>(new Map());
export const StrategyNamesProvider = Names.Provider;
export const useStrategyNames = () => useContext(Names);
export const seatTitle = (names: ReadonlyMap<string, string>, seat: string) => `Seat ${seat}${names.get(seat) ? ' · ' + names.get(seat) : ''}`;
