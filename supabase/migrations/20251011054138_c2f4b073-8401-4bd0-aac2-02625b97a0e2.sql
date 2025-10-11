-- Add username and role columns to profiles table
ALTER TABLE public.profiles
ADD COLUMN IF NOT EXISTS username TEXT UNIQUE,
ADD COLUMN IF NOT EXISTS role TEXT,
ADD COLUMN IF NOT EXISTS role_code TEXT;

-- Create role_definitions table for master data
CREATE TABLE IF NOT EXISTS public.role_definitions (
  role_name TEXT PRIMARY KEY,
  description TEXT
);

-- Insert role definitions
INSERT INTO public.role_definitions (role_name, description) VALUES
  ('fdn', 'Founder'),
  ('pm', 'Project Manager'),
  ('iot', 'IoT Developer'),
  ('smm', 'Social Media Strategist'),
  ('dev', 'Developer (Backend/Frontend)'),
  ('ux', 'UI/UX Designer'),
  ('grw', 'Growth Strategist'),
  ('exe', 'Executive Assistant')
ON CONFLICT (role_name) DO NOTHING;

-- Create function to get user by username
CREATE OR REPLACE FUNCTION public.get_user_id_by_username(username_input TEXT)
RETURNS UUID
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = public
AS $$
DECLARE
  user_id UUID;
BEGIN
  SELECT id INTO user_id
  FROM profiles
  WHERE username = username_input;
  
  RETURN user_id;
END;
$$;