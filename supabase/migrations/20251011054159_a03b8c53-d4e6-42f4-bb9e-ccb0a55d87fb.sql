-- Enable RLS on role_definitions table
ALTER TABLE public.role_definitions ENABLE ROW LEVEL SECURITY;

-- Allow everyone to read role definitions
CREATE POLICY "Anyone can view role definitions"
ON public.role_definitions
FOR SELECT
TO authenticated
USING (true);