import { useQuery } from "@tanstack/react-query";
import { supabase } from "@/integrations/supabase/client";

const fetchCurrentUserId = async (): Promise<string | null> => {
  const { data, error } = await supabase.auth.getUser();

  if (error) throw error;

  return data.user?.id ?? null;
};

export const useCurrentUserId = () =>
  useQuery<string | null>({
    queryKey: ["auth", "user"],
    queryFn: fetchCurrentUserId,
    staleTime: 1000 * 60,
  });
