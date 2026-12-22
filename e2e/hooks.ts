import { QueryClient, useMutation, useQuery } from '@tanstack/react-query';
import { useMutation as useVueMutation, useQuery as useVueQuery } from '@tanstack/vue-query';
import { createData, type Book, type Loan, type Request } from './library/src/index';

const request: Request = async () => null;
const { api } = createData({ request });
const client = new QueryClient();
type Same<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;
const yes = <T extends true>(): T | undefined => undefined;

// A caller spreads the options and overrides any of them; `select` decides the type of `data`.
export function useTitle(id: string) {
  const book = useQuery({ ...api.get_book({ id }), staleTime: 60_000, select: (b) => b.title });
  yes<Same<typeof book.data, string | undefined>>();
  return book;
}

export function useCheckOut(done: (loan: Loan) => void) {
  return useMutation({
    ...api.check_out_book,
    retry: 2,
    onSuccess: (loan) => {
      yes<Same<typeof loan, Loan>>();
      done(loan);
    },
  });
}

// Vue takes `enabled` as a getter.
export function useVueTitle(id: string, open: () => boolean) {
  const book = useVueQuery({
    ...api.get_book({ id }),
    enabled: open,
    staleTime: 60_000,
    select: (b) => b.title,
  });
  yes<Same<typeof book.data.value, string | undefined>>();
  return book;
}

export const useVueCheckOut = () =>
  useVueMutation({
    ...api.check_out_book,
    retry: 2,
    onSuccess: (loan) => yes<Same<typeof loan, Loan>>(),
  });

// The key carries the type of its data.
const { queryKey } = api.get_book({ id: 'b1' });
export const cached = client.getQueryData(queryKey);
yes<Same<typeof cached, Book | undefined>>();
client.setQueryData(queryKey, (old) => old && { ...old, title: 'Emma' });
// @ts-expect-error a title is a string
client.setQueryData(queryKey, (old) => old && { ...old, title: 7 });
export const ensured = client.ensureQueryData(api.get_book({ id: 'b1' }));
yes<Same<typeof ensured, Promise<Book>>>();
